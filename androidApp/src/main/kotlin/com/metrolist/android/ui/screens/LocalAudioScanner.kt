package com.metrolist.android.ui.screens

import android.Manifest
import android.content.ContentUris
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import android.widget.Toast
import com.metrolist.shared.db.MusicDatabase
import com.metrolist.shared.model.AlbumTiny
import com.metrolist.shared.model.ArtistTiny
import com.metrolist.shared.model.PlaylistItem
import com.metrolist.shared.model.SongItem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import java.text.Normalizer
import java.util.Locale
import java.util.TreeSet
import java.util.regex.Pattern

/**
 * Kotlin port of YT Music Ultra's LocalAudio + AudioMatchIndex.
 *
 * Scans readable MediaStore audio in place (never renaming, copying, transcoding, or deleting files)
 * and conservatively matches each file against all tracks in the user's Room library playlists.
 */
data class ScannedAudioFile(
    val id: String,
    val uri: String,
    val displayName: String,
    val title: String,
    val artist: String,
    val album: String,
    val durationMs: Long,
    val sizeBytes: Long,
    val mimeType: String,
    val matchedSongId: String? = null,
    val isVoiceRecording: Boolean = false,
)

data class DeviceScanResult(
    val permissionGranted: Boolean,
    val allFiles: List<ScannedAudioFile> = emptyList(),
    val matchedBySongId: Map<String, ScannedAudioFile> = emptyMap(),
    val matchedSongItemsById: Map<String, SongItem> = emptyMap(),
    val unmatchedFiles: List<ScannedAudioFile> = emptyList(),
    val playlistMatchedSongIds: Map<String, List<String>> = emptyMap(),
    val playlistMatchedFiles: Map<String, List<ScannedAudioFile>> = emptyMap(),
    val playlistMatchedSongItems: Map<String, List<SongItem>> = emptyMap(),
    val playlistAllSongItems: Map<String, List<SongItem>> = emptyMap(),
    val playlistTotalCounts: Map<String, Int> = emptyMap(),
    val playlists: List<PlaylistItem> = emptyList(),
    val scanDurationMs: Long = 0L,
)

object LocalAudioScanner {
    fun requiredPermission(): String =
        if (Build.VERSION.SDK_INT >= 33) {
            Manifest.permission.READ_MEDIA_AUDIO
        } else {
            Manifest.permission.READ_EXTERNAL_STORAGE
        }

    fun hasPermission(context: Context): Boolean =
        context.checkSelfPermission(requiredPermission()) == PackageManager.PERMISSION_GRANTED

    fun playExternalAudio(
        context: Context,
        file: ScannedAudioFile,
    ) {
        val intent =
            Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(Uri.parse(file.uri), file.mimeType.ifBlank { "audio/*" })
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
        runCatching { context.startActivity(intent) }
            .onFailure {
                Toast.makeText(context, "No audio player available for this file", Toast.LENGTH_SHORT).show()
            }
    }

    suspend fun scanAndMatch(
        context: Context,
        database: MusicDatabase,
        extraDownloadedSongIds: Map<String, List<String>> = emptyMap(),
        verifiedDownloadedSongIds: Set<String> = emptySet(),
    ): DeviceScanResult =
        withContext(Dispatchers.IO) {
            val started = System.currentTimeMillis()
            val playlistsRaw =
                runCatching { database.dao().libraryPlaylistsWithCounts() }
                    .getOrDefault(emptyList())

            val playlistItems =
                playlistsRaw.map { pl ->
                    PlaylistItem(
                        id = pl.playlist.browseId ?: pl.playlist.id,
                        title = pl.playlist.name,
                        author = null,
                        songCount = pl.songCount.toString(),
                        thumbnail = pl.playlist.customThumbnailUrl ?: pl.playlist.thumbnailUrl,
                        isLocal = pl.playlist.isLocal,
                    )
                }.distinctBy { it.id }

            // Build catalog from all songs stored across library playlists.
            val catalogById = LinkedHashMap<String, CatalogTrack>()
            val songItemById = LinkedHashMap<String, SongItem>()
            val playlistTrackIds = LinkedHashMap<String, MutableList<String>>()
            val playlistTotals = LinkedHashMap<String, Int>()

            for (pl in playlistsRaw) {
                val keyId = pl.playlist.browseId ?: pl.playlist.id
                playlistTotals[keyId] = pl.songCount
                val songsInPlaylist =
                    runCatching { database.dao().playlistSongs(pl.playlist.id).first() }
                        .getOrDefault(emptyList())
                val ids = playlistTrackIds.getOrPut(keyId) { ArrayList(songsInPlaylist.size) }
                for (ps in songsInPlaylist) {
                    val song = ps.song
                    ids.add(song.id)
                    if (song.id !in catalogById) {
                        val artistText = song.artists.joinToString(", ") { it.name }
                        catalogById[song.id] = CatalogTrack(song.id, song.title, artistText)
                        songItemById[song.id] =
                            SongItem(
                                id = song.id,
                                title = song.title,
                                thumbnail = song.thumbnailUrl,
                                artists = song.artists.map { ArtistTiny(id = it.id, name = it.name, thumbnail = it.thumbnailUrl) },
                                album = song.album?.let { AlbumTiny(id = it.id, name = it.title) },
                                duration = song.song.duration.toLong().takeIf { it > 0L },
                            )
                    }
                }
            }

            val granted = hasPermission(context)
            if (!granted) {
                return@withContext DeviceScanResult(
                    permissionGranted = false,
                    playlistMatchedSongIds = extraDownloadedSongIds,
                    playlistTotalCounts = playlistTotals,
                    playlists = playlistItems,
                    scanDurationMs = System.currentTimeMillis() - started,
                )
            }

            val index = AudioMatchIndex(catalogById.values.toList())
            val scanned = ArrayList<ScannedAudioFile>()
            val matchedBySongId = LinkedHashMap<String, ScannedAudioFile>()
            val unmatched = ArrayList<ScannedAudioFile>()

            val pathCol = if (Build.VERSION.SDK_INT >= 29) "relative_path" else "_data"
            val cols =
                arrayOf(
                    MediaStore.Audio.Media._ID,
                    MediaStore.Audio.Media.DISPLAY_NAME,
                    MediaStore.Audio.Media.TITLE,
                    MediaStore.Audio.Media.ARTIST,
                    MediaStore.Audio.Media.ALBUM,
                    MediaStore.Audio.Media.SIZE,
                    MediaStore.Audio.Media.MIME_TYPE,
                    MediaStore.Audio.Media.DURATION,
                    pathCol,
                )

            runCatching {
                context.contentResolver.query(
                    MediaStore.Audio.Media.EXTERNAL_CONTENT_URI,
                    cols,
                    "${MediaStore.Audio.Media.SIZE} > 0",
                    null,
                    "${MediaStore.Audio.Media._ID} ASC",
                )?.use { cursor ->
                    var visited = 0
                    while (cursor.moveToNext() && visited++ < 20_000) {
                        val rowId = cursor.getLong(0)
                        val uri = ContentUris.withAppendedId(MediaStore.Audio.Media.EXTERNAL_CONTENT_URI, rowId).toString()
                        val displayName = cursor.safeString(1)
                        val title = cursor.safeString(2)
                        val artist = cursor.safeString(3)
                        val album = cursor.safeString(4)
                        val size = cursor.getLong(5)
                        val mime = cursor.safeString(6)
                        val duration = cursor.getLong(7)
                        val relPath = if (cursor.columnCount > 8) cursor.safeString(8) else ""

                        val isRecording = isVoiceRecording(displayName, relPath) || isVoiceRecording(title, relPath)
                        val matchedId = if (isRecording) null else index.match(displayName, title, artist)

                        val file =
                            ScannedAudioFile(
                                id = matchedId ?: "local_$rowId",
                                uri = uri,
                                displayName = displayName,
                                title = title.ifBlank { displayName.substringBeforeLast('.') },
                                artist = artist,
                                album = album,
                                durationMs = duration,
                                sizeBytes = size,
                                mimeType = mime,
                                matchedSongId = matchedId,
                                isVoiceRecording = isRecording,
                            )
                        scanned.add(file)
                        if (matchedId != null) {
                            matchedBySongId.putIfAbsent(matchedId, file)
                        } else if (!isRecording) {
                            unmatched.add(file)
                        }
                    }
                }
            }

            // Combine in-app downloaded song IDs + matched local audio IDs per playlist.
            // Also run a per-playlist pass for any still-unmatched files so duplicate video IDs
            // across different playlists never cause a song to drop into "On device".
            val mergedPlaylistMap = LinkedHashMap<String, List<String>>()
            val playlistFilesMap = LinkedHashMap<String, List<ScannedAudioFile>>()
            val playlistSongItemsMap = LinkedHashMap<String, List<SongItem>>()
            for ((k, v) in extraDownloadedSongIds) {
                if (v.isNotEmpty()) mergedPlaylistMap[k] = v.distinct()
            }
            val matchedByPerPlaylist = HashSet<String>()
            for ((playlistId, trackIds) in playlistTrackIds) {
                val matchedIds = LinkedHashSet<String>()
                for (id in trackIds) {
                    if (id in matchedBySongId || id in verifiedDownloadedSongIds) {
                        matchedIds.add(id)
                    }
                }
                // Check unmatched phone files specifically against this playlist's own tracks.
                // Also allow matching a file already matched elsewhere if the same track lives in this playlist.
                val playlistTracks = trackIds.mapNotNull { catalogById[it] }.distinctBy { it.id }
                if (playlistTracks.isNotEmpty() && unmatched.isNotEmpty()) {
                    val plIndex = AudioMatchIndex(playlistTracks)
                    for (file in unmatched) {
                        val outcome = plIndex.matchWithReason(file.displayName, file.title, file.artist, playlistScoped = true)
                        if (outcome != null && outcome.songId !in matchedIds) {
                            matchedIds.add(outcome.songId)
                            matchedBySongId.putIfAbsent(outcome.songId, file.copy(matchedSongId = outcome.songId))
                            matchedByPerPlaylist.add(file.uri)
                            android.util.Log.d(
                                "LocalAudioScanner",
                                "playlistMatch pl=$playlistId file='${file.displayName}' artist='${file.artist}' -> id=${outcome.songId} (${outcome.method})",
                            )
                        }
                    }
                }
                if (matchedIds.isNotEmpty()) {
                    val combined = (mergedPlaylistMap[playlistId].orEmpty() + matchedIds).distinct()
                    mergedPlaylistMap[playlistId] = combined
                    playlistFilesMap[playlistId] = matchedIds.mapNotNull { matchedBySongId[it] }
                    playlistSongItemsMap[playlistId] = matchedIds.mapNotNull { songItemById[it] }.distinctBy { it.id }
                }
            }
            if (matchedByPerPlaylist.isNotEmpty()) {
                unmatched.removeAll { it.uri in matchedByPerPlaylist }
            }
            android.util.Log.d(
                "LocalAudioScanner",
                "scanned=${scanned.size} matchedMediaStore=${matchedBySongId.size} " +
                    "verifiedDownloads=${verifiedDownloadedSongIds.size} unmatched=${unmatched.size} " +
                    "unmatchedSample=${unmatched.take(15).joinToString(" | ") { "${it.title} — ${it.artist}" }}",
            )

            val matchedSongItems =
                matchedBySongId.keys.mapNotNull { id -> songItemById[id]?.let { id to it } }.toMap()
            val allPlaylistSongItems =
                playlistTrackIds.mapValues { (_, trackIds) ->
                    trackIds.mapNotNull { songItemById[it] }.distinctBy { it.id }
                }

            DeviceScanResult(
                permissionGranted = true,
                allFiles = scanned,
                matchedBySongId = matchedBySongId,
                matchedSongItemsById = matchedSongItems,
                unmatchedFiles = unmatched,
                playlistMatchedSongIds = mergedPlaylistMap,
                playlistMatchedFiles = playlistFilesMap,
                playlistMatchedSongItems = playlistSongItemsMap,
                playlistAllSongItems = allPlaylistSongItems,
                playlistTotalCounts = playlistTotals,
                playlists = playlistItems,
                scanDurationMs = System.currentTimeMillis() - started,
            )
        }

    private fun android.database.Cursor.safeString(index: Int): String {
        val v = getString(index)
        return if (v == null || v == "<unknown>") "" else v
    }

    private fun isVoiceRecording(
        name: String,
        path: String,
    ): Boolean {
        val hay = "$path/$name".lowercase(Locale.ROOT)
        return hay.contains("call recording") ||
            hay.contains("callrecord") ||
            hay.contains("voice recorder") ||
            hay.contains("voicerecorder") ||
            hay.contains("/recordings/") ||
            hay.contains("sound_recorder") ||
            hay.contains("whatsapp audio") ||
            hay.contains("ptt-")
    }
}

internal data class CatalogTrack(
    val id: String,
    val title: String,
    val artist: String,
)

data class MatchOutcome(
    val songId: String,
    val method: String,
)

/**
 * Exact deterministic matching rules for associating MediaStore audio with Music Ultra playlists.
 *
 * - Global pass (`playlistScoped = false`): conservative (requires ID, exact title+artist, or unique title with artist overlap).
 * - Per-playlist pass (`playlistScoped = true`): allows unique base-title match when YouTube Music's
 *   `- Topic` channel credits a different role (e.g. composer vs singer), while still rejecting
 *   version/remix/live/slowed mismatches.
 */
internal class AudioMatchIndex(tracks: List<CatalogTrack>) {
    private class Entry(
        val id: String,
        val title: String,
        val artist: String,
        val name: String,
        val baseName: String,
        val versionTags: Set<String>,
        val titleWords: Set<String>,
        val artistWords: Set<String>,
    )

    private val entries = ArrayList<Entry>(tracks.size)
    private val exact = HashMap<String, MutableList<Entry>>()
    private val names = HashMap<String, MutableList<Entry>>()
    private val baseNames = HashMap<String, MutableList<Entry>>()
    private val ids = HashSet<String>(tracks.size)

    init {
        for (t in tracks) {
            val cleanedTitle = clean(t.title)
            val normArtist = artist(t.artist)
            val strippedName = titleName(t.title)
            val strippedBase = baseTitleName(t.title)
            val entry =
                Entry(
                    id = t.id,
                    title = cleanedTitle,
                    artist = normArtist,
                    name = strippedName,
                    baseName = strippedBase,
                    versionTags = versionTags(t.title),
                    titleWords = tokens(strippedName),
                    artistWords = artistTokens(normArtist),
                )
            entries.add(entry)
            ids.add(entry.id)
            exact.getOrPut("$cleanedTitle\u0000$normArtist") { ArrayList() }.add(entry)
            names.getOrPut(strippedName) { ArrayList() }.add(entry)
            if (strippedBase.isNotEmpty()) {
                baseNames.getOrPut(strippedBase) { ArrayList() }.add(entry)
            }
        }
    }

    fun match(
        filename: String?,
        title: String?,
        performer: String?,
        playlistScoped: Boolean = false,
    ): String? = matchWithReason(filename, title, performer, playlistScoped)?.songId

    fun matchWithReason(
        filename: String?,
        title: String?,
        performer: String?,
        playlistScoped: Boolean = false,
    ): MatchOutcome? {
        val file = filename.orEmpty()
        val fileVersions = versionTags(title) + versionTags(file)

        val bracketMatcher = BRACKET_PATTERN.matcher(file)
        if (bracketMatcher.find()) {
            val id = bracketMatcher.group(1)
            if (id != null && (!playlistScoped || id in ids)) return MatchOutcome(id, "exact_bracket_id")
        }

        val suffixMatcher = SUFFIX_PATTERN.matcher(file)
        if (suffixMatcher.find()) {
            val candidate = suffixMatcher.group(1)
            if (candidate != null && candidate in ids) return MatchOutcome(candidate, "exact_suffix_id")
        }

        val t = clean(title)
        val a = artist(performer)
        var found: String? = null

        if (t.isNotEmpty() && a.isNotEmpty() && a != "unknown") {
            exact["$t\u0000$a"]?.let { hits ->
                for (e in hits) {
                    if (found != null && found != e.id) return null
                    found = e.id
                }
                if (found != null) return MatchOutcome(found, "exact_title_artist")
            }
        }

        val want = titleName(title)
        val same = if (want.isEmpty()) null else names[want]
        if (same != null && same.size == 1) {
            val only = same[0]
            if (a.isEmpty() || a == "unknown" || only.artist.isEmpty() || artistOverlap(a, only.artist)) {
                return MatchOutcome(only.id, "unique_title_name")
            }
        } else if (same != null && same.size > 1) {
            found = null
            for (e in same) {
                if (a.isNotEmpty() && a != "unknown" && artistOverlap(a, e.artist)) {
                    if (found != null && found != e.id) return null
                    found = e.id
                }
            }
            if (found != null) return MatchOutcome(found, "title_name_artist_overlap")
        }

        val wantBase = baseTitleName(title)
        val sameBase = if (wantBase.isEmpty()) null else baseNames[wantBase]
        if (sameBase != null && sameBase.size == 1) {
            val only = sameBase[0]
            val versionsCompatible = versionsCompatible(fileVersions, only.versionTags)
            if (versionsCompatible && (a.isEmpty() || a == "unknown" || only.artist.isEmpty() || artistOverlap(a, only.artist))) {
                return MatchOutcome(only.id, "unique_base_title_artist_ok")
            }
            // In a single playlist scope, YouTube Music's "- Topic" uploader often names the composer
            // while the playlist credits the singer (e.g. Jeet Ganguly - Topic vs Arijit Singh).
            if (playlistScoped && versionsCompatible) {
                return MatchOutcome(only.id, "playlist_scoped_unique_base_title")
            }
        } else if (sameBase != null && sameBase.size > 1) {
            val compatible = sameBase.filter { versionsCompatible(fileVersions, it.versionTags) }
            val overlapping =
                compatible.filter { a.isNotEmpty() && a != "unknown" && artistOverlap(a, it.artist) }
            if (overlapping.size == 1) return MatchOutcome(overlapping[0].id, "base_title_artist_overlap")
            if (playlistScoped && compatible.size == 1) return MatchOutcome(compatible[0].id, "playlist_scoped_version_filtered_base_title")
        }

        if (want.isNotEmpty()) {
            val stemTokens = tokens(stripped(clean(file.replaceFirst(EXT_REGEX, "").replaceFirst(DUP_SUFFIX_REGEX, ""))))
            if (!stemTokens.containsAll(tokens(want))) return null
        }
        return matchFilename(file, fileVersions)?.let { MatchOutcome(it, "filename_match") }
    }

    private fun matchFilename(
        name: String,
        fileVersions: Set<String>,
    ): String? {
        val stem = clean(name.replaceFirst(EXT_REGEX, "").replaceFirst(DUP_SUFFIX_REGEX, "")).replaceFirst(LEADING_NUM_REGEX, "")
        if (stem.isEmpty()) return null
        val words = tokens(stem)
        var found: String? = null
        for (e in entries) {
            if (!versionsCompatible(fileVersions, e.versionTags)) continue
            if (e.titleWords.isEmpty() || !words.containsAll(e.titleWords)) continue
            val rest = LinkedHashSet(words)
            rest.removeAll(e.titleWords)
            val artistInName = e.artistWords.isNotEmpty() && words.containsAll(e.artistWords)
            rest.removeAll { it in e.artistWords || it in DESCRIPTORS }
            if (rest.isNotEmpty()) continue
            if (!artistInName) {
                val unique = names[e.name]?.size == 1
                if (!unique) continue
            }
            if (found != null && found != e.id) return null
            found = e.id
        }
        return found
    }

    companion object {
        private val BRACKET_PATTERN = Pattern.compile("\\[([A-Za-z0-9_-]{11})](?:\\s*\\([0-9]+\\))?\\.[A-Za-z0-9]+$")
        private val SUFFIX_PATTERN = Pattern.compile("(?:^|[ _-])([A-Za-z0-9_-]{11})\\.[A-Za-z0-9]+$")
        private val NON_ALNUM_REGEX = Regex("[^\\p{L}\\p{N}]+")
        private val TOPIC_SUFFIX_REGEX = Regex("(?i)\\s*[-–]\\s*topic\\s*$")
        private val FEAT_REGEX = Regex("(?i)\\s+(feat\\.?|featuring|ft\\.?)\\s+")
        private val ARTIST_SPLIT_REGEX = Regex("[,;&/]+|\\s+&\\s+")
        private val BRACKET_CONTENT = Pattern.compile("[\\(\\[]([^\\)\\]]*)[\\)\\]]")
        private val VERSION_WORDS = Pattern.compile("(?i)remix|live|cover|acoustic|karaoke|mashup|reprise|unplugged|version|edit|mix|medley|lofi|slowed|reverb")
        private val EXT_REGEX = Regex("\\.[A-Za-z0-9]{2,5}$")
        private val DUP_SUFFIX_REGEX = Regex("\\s*\\([0-9]+\\)\\s*$")
        private val LEADING_NUM_REGEX = Regex("^[0-9]+ ")

        private val DESCRIPTORS =
            setOf(
                "official", "video", "audio", "lyrics", "lyric", "lyrical", "hd", "4k", "8k",
                "full", "song", "songs", "music", "visualizer", "visualiser", "mv", "hq",
                "remastered", "remaster", "320kbps", "kbps", "128kbps", "mp3", "status",
                "dj", "free", "download", "new", "best",
            )

        private fun clean(s: String?): String {
            if (s.isNullOrEmpty()) return ""
            return Normalizer.normalize(s, Normalizer.Form.NFKC)
                .lowercase(Locale.ROOT)
                .replace(NON_ALNUM_REGEX, " ")
                .trim()
        }

        private fun artist(s: String?): String {
            if (s.isNullOrEmpty()) return ""
            val value =
                Normalizer.normalize(s, Normalizer.Form.NFKC)
                    .lowercase(Locale.ROOT)
                    .replace(TOPIC_SUFFIX_REGEX, "")
                    .replace(FEAT_REGEX, ",")
            val people = TreeSet<String>()
            for (part in value.split(ARTIST_SPLIT_REGEX)) {
                val person = clean(part).removeSuffix(" topic").trim()
                if (person.isNotEmpty()) people.add(person)
            }
            return people.joinToString("|")
        }

        private fun tokens(cleaned: String): LinkedHashSet<String> {
            val out = LinkedHashSet<String>()
            if (cleaned.isNotEmpty()) {
                for (t in cleaned.split(' ')) {
                    if (t.isNotEmpty()) out.add(t)
                }
            }
            return out
        }

        private fun stripped(cleaned: String): String {
            val kept = tokens(cleaned).filterNot { it in DESCRIPTORS }
            return if (kept.isEmpty()) cleaned else kept.joinToString(" ")
        }

        private val DISTINCT_VERSION_TAGS =
            setOf("remix", "live", "cover", "acoustic", "karaoke", "mashup", "reprise", "unplugged", "lofi", "slowed", "reverb")

        private fun versionTags(raw: String?): Set<String> {
            if (raw.isNullOrEmpty()) return emptySet()
            return tokens(clean(raw)).filter { it in DISTINCT_VERSION_TAGS }.toSet()
        }

        private fun versionsCompatible(
            fileVersions: Set<String>,
            trackVersions: Set<String>,
        ): Boolean = fileVersions == trackVersions

        private fun baseTitleName(raw: String?): String {
            if (raw.isNullOrEmpty()) return ""
            val cleanedRaw = raw.replaceFirst(DUP_SUFFIX_REGEX, "")
            val strippedBrackets = BRACKET_CONTENT.matcher(cleanedRaw).replaceAll(" ")
            return stripped(clean(strippedBrackets))
        }

        private fun titleName(raw: String?): String {
            if (raw.isNullOrEmpty()) return ""
            val cleanedRaw = raw.replaceFirst(DUP_SUFFIX_REGEX, "")
            val m = BRACKET_CONTENT.matcher(cleanedRaw)
            val sb = StringBuffer()
            while (m.find()) {
                val inner = m.group(1).orEmpty()
                val replacement = if (VERSION_WORDS.matcher(inner).find()) " $inner " else " "
                m.appendReplacement(sb, java.util.regex.Matcher.quoteReplacement(replacement))
            }
            m.appendTail(sb)
            return stripped(clean(sb.toString()))
        }

        private fun artistTokens(normalized: String): Set<String> {
            val out = LinkedHashSet<String>()
            for (person in normalized.split('|')) {
                out.addAll(tokens(person))
            }
            return out
        }

        private fun artistOverlap(
            a: String,
            b: String,
        ): Boolean {
            if (a.isEmpty() || b.isEmpty()) return false
            for (pa in a.split('|')) {
                for (pb in b.split('|')) {
                    if (pa == pb) return true
                    val ta = tokens(pa)
                    val tb = tokens(pb)
                    if (ta.isNotEmpty() && tb.isNotEmpty() && (tb.containsAll(ta) || ta.containsAll(tb))) {
                        return true
                    }
                }
            }
            return false
        }
    }
}
