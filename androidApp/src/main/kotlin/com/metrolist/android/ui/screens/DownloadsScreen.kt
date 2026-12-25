@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package com.metrolist.android.ui.screens

import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.LinearWavyProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import kotlinx.coroutines.launch
import android.widget.Toast
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import coil3.request.crossfade
import com.metrolist.android.playback.AudioCacheManager
import com.metrolist.android.playback.DownloadQueueState
import com.metrolist.android.playback.DownloadRequest
import com.metrolist.android.playback.LocalPlayerConnection
import com.metrolist.android.playback.SongDownloadManager
import com.metrolist.android.playback.isRunnable
import com.metrolist.android.viewmodels.LibraryViewModel
import com.metrolist.shared.db.MusicDatabase
import com.metrolist.shared.generated.resources.Res
import com.metrolist.shared.generated.resources.continue_action
import com.metrolist.shared.generated.resources.dismiss
import com.metrolist.shared.generated.resources.download_cancel_all
import com.metrolist.shared.generated.resources.download_cancel_all_confirmation
import com.metrolist.shared.generated.resources.download_error_generic
import com.metrolist.shared.generated.resources.download_pause_all
import com.metrolist.shared.generated.resources.download_paused
import com.metrolist.shared.generated.resources.download_queue_pending
import com.metrolist.shared.generated.resources.download_resume_all
import com.metrolist.shared.generated.resources.downloading
import com.metrolist.shared.generated.resources.downloads_failed_banner
import com.metrolist.shared.generated.resources.pause
import com.metrolist.shared.generated.resources.queued
import com.metrolist.shared.generated.resources.remove
import com.metrolist.shared.generated.resources.retry
import com.metrolist.shared.generated.resources.see_all
import com.metrolist.shared.model.AlbumItem
import com.metrolist.shared.model.PlaylistItem
import com.metrolist.shared.model.SongItem
import com.metrolist.shared.ui.components.PopupVisibility
import com.metrolist.shared.ui.icons.MetrolistIcons
import com.metrolist.shared.ui.settings.StorageConfirmationDialog
import com.metrolist.shared.viewmodels.DownloadsPlaylistSorter
import org.jetbrains.compose.resources.pluralStringResource
import org.jetbrains.compose.resources.stringResource
import org.koin.compose.koinInject

private val ScreenBg = Color(0xFF0A0A0A)
private val RowSurface = Color(0xFF161616)
private val Muted = Color(0xFF9E9E9E)
private val PillInactive = Color(0xFF1E1E1E)

private enum class DownloadsTab(val label: String) {
    PLAYLISTS("Playlists"),
    SONGS("Songs"),
    ARTISTS("Artists"),
    ALBUMS("Albums"),
    DEVICE("On device"),
    QUEUE("Queue"),
}

@Composable
fun DownloadsScreen(
    onNavigateBack: () -> Unit,
    requestCancelAllConfirmation: Boolean = false,
    onCancelAllConfirmationShown: () -> Unit = {},
) {
    val context = LocalContext.current
    val manager: SongDownloadManager = koinInject()
    val audioCacheManager: AudioCacheManager = koinInject()
    val database: MusicDatabase = koinInject()
    val playerConnection = LocalPlayerConnection.current
    val libraryViewModel = remember(database) { LibraryViewModel(database) }
    val libState by libraryViewModel.shared.uiState.collectAsStateWithLifecycle()
    val requests by manager.requests.collectAsStateWithLifecycle()
    val pending = remember(requests) { requests.pendingDownloads() }
    val scope = rememberCoroutineScope()

    var activeTab by remember { mutableStateOf(DownloadsTab.PLAYLISTS) }
    var selectedPlaylist by remember { mutableStateOf<PlaylistItem?>(null) }
    var showCancelAllDialog by remember { mutableStateOf(false) }
    var scanTrigger by remember { mutableIntStateOf(0) }
    var isScanning by remember { mutableStateOf(false) }
    var scanResult by remember {
        mutableStateOf(
            DeviceScanResult(permissionGranted = LocalAudioScanner.hasPermission(context)),
        )
    }

    val permissionLauncher =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            if (granted) {
                scanTrigger++
            } else {
                scanResult = scanResult.copy(permissionGranted = false)
            }
        }

    // Auto-rescan whenever the user returns to Music Ultra (e.g. right after downloading in YouTube Ultra).
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner) {
        val observer =
            LifecycleEventObserver { _, event ->
                if (event == Lifecycle.Event.ON_RESUME && LocalAudioScanner.hasPermission(context)) {
                    scanTrigger++
                }
            }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    LaunchedEffect(Unit) {
        libraryViewModel.shared.refresh()
    }

    val completedDownloadCount =
        remember(requests) { requests.count { it.state == DownloadQueueState.COMPLETED } }

    LaunchedEffect(completedDownloadCount) {
        libraryViewModel.shared.refresh()
    }

    LaunchedEffect(database, libState.downloadedCollectionSongIds, scanTrigger, completedDownloadCount) {
        isScanning = true
        // Query verified durable KIND_DOWNLOAD entries (readSpanProbe = true) — never raw streaming cache.
        val allCatalogIds =
            libState.downloadedSongs.map { it.id }.toMutableSet().apply {
                addAll(libState.downloadedCollectionSongIds.values.flatten())
            }
        val extraPlaylistIds =
            runCatching { database.dao().libraryPlaylistsWithCounts() }
                .getOrDefault(emptyList())
                .map { it.playlist.id }
        if (extraPlaylistIds.isNotEmpty()) {
            runCatching { database.dao().playlistMembersByIds(extraPlaylistIds) }
                .getOrDefault(emptyList())
                .forEach { allCatalogIds.add(it.songId) }
        }
        val verifiedInternalDownloads =
            runCatching { audioCacheManager.downloadedIds(allCatalogIds) }
                .getOrDefault(emptySet())
        scanResult =
            LocalAudioScanner.scanAndMatch(
                context = context,
                database = database,
                extraDownloadedSongIds = libState.downloadedCollectionSongIds,
                verifiedDownloadedSongIds = verifiedInternalDownloads,
            )
        isScanning = false
    }

    LaunchedEffect(requestCancelAllConfirmation) {
        if (requestCancelAllConfirmation) {
            showCancelAllDialog = true
            activeTab = DownloadsTab.QUEUE
            onCancelAllConfirmationShown()
        }
    }

    val downloadedSongs = libState.downloadedSongs
    val downloadedAlbums = libState.downloadedAlbums
    val matchedLocalFiles = remember(scanResult) { scanResult.matchedBySongId.values.toList() }
    val unmatchedLocalFiles = scanResult.unmatchedFiles
    val collectionMap = scanResult.playlistMatchedSongIds

    val allPlaylists =
        remember(libState.items, scanResult.playlists) {
            (scanResult.playlists + libState.items.filterIsInstance<PlaylistItem>()).distinctBy { it.id }
        }
    val sortedPlaylists =
        remember(allPlaylists, collectionMap) {
            DownloadsPlaylistSorter.sortPlaylists(allPlaylists, collectionMap)
        }
    val playlistsWithDownloadsCount =
        remember(sortedPlaylists, collectionMap) {
            sortedPlaylists.count { DownloadsPlaylistSorter.downloadedCountFor(it, collectionMap) > 0 }
        }
    val totalOfflineCount =
        remember(downloadedSongs, scanResult.matchedBySongId) {
            (downloadedSongs.map { it.id } + scanResult.matchedBySongId.keys).distinct().size
        }

    val downloadedArtists =
        remember(downloadedSongs, matchedLocalFiles) {
            val fromDownloaded: List<Pair<String, String?>> =
                downloadedSongs.map { song ->
                    (song.artists.firstOrNull()?.name?.takeIf(String::isNotBlank) ?: "Unknown artist") to song.thumbnail
                }
            val fromLocal: List<Pair<String, String?>> =
                matchedLocalFiles.map { file ->
                    file.artist.ifBlank { "Unknown artist" } to null
                }
            (fromDownloaded + fromLocal)
                .groupBy { it.first }
                .entries
                .sortedByDescending { it.value.size }
        }

    BackHandler(enabled = selectedPlaylist != null) {
        selectedPlaylist = null
    }

    selectedPlaylist?.let { opened ->
        val matchedSongItems = scanResult.playlistMatchedSongItems[opened.id].orEmpty()
        val inAppIds = libState.downloadedCollectionSongIds[opened.id].orEmpty().toSet()
        val playlistSongs =
            remember(downloadedSongs, inAppIds, matchedSongItems) {
                (downloadedSongs.filter { it.id in inAppIds } + matchedSongItems).distinctBy { it.id }
            }
        Column(
            modifier =
                Modifier
                    .fillMaxSize()
                    .background(ScreenBg)
                    .statusBarsPadding()
                    .navigationBarsPadding(),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(onClick = { selectedPlaylist = null }, shapes = IconButtonDefaults.shapes()) {
                    Icon(
                        imageVector = MetrolistIcons.AutoMirrored.Filled.ArrowBack,
                        contentDescription = "Back",
                        tint = Color.White,
                    )
                }
                Text(
                    text = opened.title,
                    color = Color.White,
                    fontSize = 20.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f).padding(start = 4.dp),
                )
                IconButton(
                    onClick = {
                        // Download ONLY the missing songs (never re-download the ones already on phone!).
                        val allInPlaylist = scanResult.playlistAllSongItems[opened.id].orEmpty()
                        val alreadyOfflineIds = playlistSongs.map { it.id }.toSet()
                        val missingSongs = allInPlaylist.filter { it.id !in alreadyOfflineIds }
                        when {
                            allInPlaylist.isEmpty() -> {
                                // Playlist tracks aren't cached in Room yet; fall back to YouTube Ultra.
                                YouTubeUltraRedirect.openPlaylistDownload(context, opened.id, opened.title, "audio")
                            }
                            missingSongs.isEmpty() -> {
                                Toast.makeText(context, "All ${allInPlaylist.size} songs already offline", Toast.LENGTH_SHORT).show()
                            }
                            else -> {
                                // Deduplicate against in-flight requests so repeated taps never double-queue.
                                val inFlightIds =
                                    requests
                                        .filter {
                                            it.state == DownloadQueueState.QUEUED ||
                                                it.state == DownloadQueueState.RUNNING
                                        }.map { it.song.id }
                                        .toSet()
                                val toQueue = missingSongs.filter { it.id !in inFlightIds }.distinctBy { it.id }
                                if (toQueue.isEmpty()) {
                                    Toast.makeText(
                                        context,
                                        "${missingSongs.size} missing already in queue",
                                        Toast.LENGTH_SHORT,
                                    ).show()
                                } else {
                                    scope.launch {
                                        // Pass playlistId = null so SongDownloadManager.enqueue() does NOT reject
                                        // untracked playlists (line 444: manualPlaylistId !in readTrackedPlaylistIds()).
                                        val queued = manager.downloadAll(toQueue, playlistId = null)
                                        val names = toQueue.take(2).joinToString(", ") { it.title }
                                        android.util.Log.d(
                                            "DownloadsScreen",
                                            "missingDownload pl=${opened.id} attempted=${toQueue.size} queued=$queued tracks=[${toQueue.joinToString { "${it.id}:${it.title}" }}]",
                                        )
                                        val msg =
                                            when {
                                                queued > 0 && toQueue.size == 1 -> "Downloading \"$names\""
                                                queued > 0 -> "Downloading $queued missing songs ($names)"
                                                else -> "Could not queue: $names"
                                            }
                                        Toast.makeText(context, msg, Toast.LENGTH_SHORT).show()
                                    }
                                }
                            }
                        }
                    },
                    shapes = IconButtonDefaults.shapes(),
                ) {
                    Icon(
                        imageVector = MetrolistIcons.Outlined.Download,
                        contentDescription = "Download in YouTube Ultra",
                        tint = Color.White,
                    )
                }
            }
            if (playlistSongs.isEmpty()) {
                DownloadsEmptyState(
                    title = "No offline songs in this playlist",
                    hint = "Tap the download button above to download it in YouTube Ultra.",
                )
            } else {
                // Play + Shuffle action pills matching native YT Music Ultra playlist view.
                Row(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Surface(
                        color = Color.White,
                        shape = CircleShape,
                        modifier =
                            Modifier.clickable {
                                playerConnection?.playQueue(playlistSongs, queueTitle = opened.title)
                            },
                    ) {
                        Row(
                            modifier = Modifier.padding(horizontal = 18.dp, vertical = 9.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(
                                MetrolistIcons.Filled.PlayArrow,
                                contentDescription = "Play",
                                tint = Color.Black,
                                modifier = Modifier.size(18.dp),
                            )
                            Spacer(Modifier.width(6.dp))
                            Text("Play", color = Color.Black, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
                        }
                    }
                    Surface(
                        color = PillInactive,
                        shape = CircleShape,
                        modifier =
                            Modifier.clickable {
                                playerConnection?.playQueue(playlistSongs.shuffled(), queueTitle = opened.title)
                            },
                    ) {
                        Row(
                            modifier = Modifier.padding(horizontal = 18.dp, vertical = 9.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(
                                MetrolistIcons.Default.Shuffle,
                                contentDescription = "Shuffle",
                                tint = Color.White,
                                modifier = Modifier.size(18.dp),
                            )
                            Spacer(Modifier.width(6.dp))
                            Text("Shuffle", color = Color.White, fontSize = 14.sp, fontWeight = FontWeight.Medium)
                        }
                    }
                }
                LazyColumn(
                    contentPadding = PaddingValues(top = 4.dp, bottom = 28.dp),
                    modifier = Modifier.fillMaxSize(),
                ) {
                    items(playlistSongs, key = { "pl_song:${it.id}" }, contentType = { "song" }) { song ->
                        DownloadedSongRow(song) {
                            // Play straight inside Music Ultra's own player with full queue (no "Open with" dialog).
                            val idx = playlistSongs.indexOfFirst { it.id == song.id }.coerceAtLeast(0)
                            val queue = playlistSongs.drop(idx) + playlistSongs.take(idx)
                            playerConnection?.playQueue(queue, queueTitle = opened.title)
                        }
                    }
                }
            }
        }
        return
    }

    Column(
        modifier =
            Modifier
                .fillMaxSize()
                .background(ScreenBg)
                .statusBarsPadding()
                .navigationBarsPadding(),
    ) {
        // Compact, sleek top bar matching Home (NOT a giant Android Settings header).
        Row(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 8.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(onClick = onNavigateBack, shapes = IconButtonDefaults.shapes()) {
                Icon(
                    imageVector = MetrolistIcons.AutoMirrored.Filled.ArrowBack,
                    contentDescription = "Back",
                    tint = Color.White,
                )
            }
            Text(
                text = "Downloads",
                color = Color.White,
                fontSize = 22.sp,
                fontWeight = FontWeight.SemiBold,
                letterSpacing = (-0.4).sp,
                modifier = Modifier.weight(1f).padding(start = 4.dp),
            )
            IconButton(
                onClick = {
                    if (LocalAudioScanner.hasPermission(context)) {
                        scanTrigger++
                    } else {
                        permissionLauncher.launch(LocalAudioScanner.requiredPermission())
                    }
                },
                shapes = IconButtonDefaults.shapes(),
            ) {
                Icon(
                    imageVector = MetrolistIcons.Default.Refresh,
                    contentDescription = "Scan phone",
                    tint = Color.White,
                )
            }
            if (pending.any { it.state.isRunnable }) {
                IconButton(onClick = manager::pauseAll, shapes = IconButtonDefaults.shapes()) {
                    Icon(MetrolistIcons.Filled.Pause, stringResource(Res.string.download_pause_all), tint = Color.White)
                }
            }
            if (pending.any { it.state == DownloadQueueState.PAUSED }) {
                IconButton(onClick = manager::resumeAll, shapes = IconButtonDefaults.shapes()) {
                    Icon(MetrolistIcons.Filled.PlayArrow, stringResource(Res.string.download_resume_all), tint = Color.White)
                }
            }
            if (pending.isNotEmpty()) {
                IconButton(onClick = { showCancelAllDialog = true }, shapes = IconButtonDefaults.shapes()) {
                    Icon(MetrolistIcons.Default.Close, stringResource(Res.string.download_cancel_all), tint = Color.White)
                }
            }
        }

        // Sleek horizontally scrollable pill tabs (clean labels, no count badges).
        Row(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            DownloadsTab.entries.forEach { tab ->
                val selected = tab == activeTab
                Surface(
                    color = if (selected) Color.White else PillInactive,
                    shape = CircleShape,
                    modifier = Modifier.clickable { activeTab = tab },
                ) {
                    Text(
                        text = tab.label,
                        color = if (selected) Color.Black else Color.White,
                        fontSize = 13.sp,
                        fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                        maxLines = 1,
                        modifier = Modifier.padding(horizontal = 15.dp, vertical = 8.dp),
                    )
                }
            }
        }

        if (!scanResult.permissionGranted) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = "Allow audio access to find downloaded songs",
                    color = Muted,
                    fontSize = 13.sp,
                    modifier = Modifier.weight(1f),
                )
                Spacer(Modifier.width(12.dp))
                Surface(
                    color = Color.White,
                    shape = CircleShape,
                    modifier = Modifier.clickable { permissionLauncher.launch(LocalAudioScanner.requiredPermission()) },
                ) {
                    Text(
                        text = "Scan",
                        color = Color.Black,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.padding(horizontal = 16.dp, vertical = 7.dp),
                    )
                }
            }
        }

        if (isScanning) {
            LinearProgressIndicator(
                color = Color.White,
                trackColor = PillInactive,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp).height(2.dp).clip(CircleShape),
            )
            Spacer(Modifier.height(6.dp))
        }

        when (activeTab) {
            DownloadsTab.PLAYLISTS -> {
                if (sortedPlaylists.isEmpty()) {
                    DownloadsEmptyState(
                        title = "No playlists yet",
                        hint = "Your library playlists appear here, sorted with downloaded ones on top.",
                    )
                } else {
                    LazyColumn(
                        contentPadding = PaddingValues(top = 4.dp, bottom = 28.dp),
                        modifier = Modifier.fillMaxSize(),
                    ) {
                        items(
                            items = sortedPlaylists,
                            key = { "pl:${it.id}" },
                            contentType = { "playlist" },
                        ) { playlist ->
                            val dlCount = DownloadsPlaylistSorter.downloadedCountFor(playlist, collectionMap)
                            val totalCount = scanResult.playlistTotalCounts[playlist.id] ?: playlistTotalCount(playlist.songCount)
                            val hasDl = dlCount > 0
                            // Open, flat Spotify/Home-style row (no heavy dark card box or harsh badge pill).
                            Row(
                                modifier =
                                    Modifier
                                        .fillMaxWidth()
                                        .clickable {
                                            // Open the playlist's offline songs to play (download lives inside).
                                            selectedPlaylist = playlist
                                        }
                                        .padding(horizontal = 16.dp, vertical = 9.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                AsyncImage(
                                    model =
                                        remember(playlist.thumbnail) {
                                            ImageRequest.Builder(context)
                                                .data(playlist.thumbnail)
                                                .size(168)
                                                .crossfade(false)
                                                .build()
                                        },
                                    contentDescription = playlist.title,
                                    contentScale = ContentScale.Crop,
                                    modifier =
                                        Modifier
                                            .size(56.dp)
                                            .clip(RoundedCornerShape(8.dp))
                                            .background(RowSurface),
                                )
                                Spacer(Modifier.width(14.dp))
    Column(modifier = Modifier.weight(1f)) {
                                    Text(
                                        text = playlist.title,
                                        color = Color.White,
                                        fontSize = 15.sp,
                                        fontWeight = FontWeight.Medium,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    Spacer(Modifier.height(2.dp))
                                    Text(
                                        text =
                                            when {
                                                hasDl && totalCount > 0 -> "$dlCount of $totalCount"
                                                hasDl -> "$dlCount downloaded"
                                                totalCount > 0 -> songCountLabel(totalCount)
                                                else -> "Playlist"
                                            },
                                        color = Muted,
                                        fontSize = 13.sp,
                                        maxLines = 1,
                                    )
                                }
                            }
                        }
                    }
                }
            }

            DownloadsTab.SONGS -> {
                val allSongs =
                    remember(downloadedSongs, scanResult.matchedSongItemsById) {
                        (downloadedSongs + scanResult.matchedSongItemsById.values).distinctBy { it.id }
                    }
                if (allSongs.isEmpty()) {
                    DownloadsEmptyState(
                        title = "No offline songs yet",
                        hint =
                            if (!scanResult.permissionGranted) {
                                "Tap Scan above to find audio files already on your phone."
                            } else {
                                "Downloaded songs and phone files matched to your playlists appear here."
                            },
                    )
                } else {
                    LazyColumn(
                        contentPadding = PaddingValues(top = 4.dp, bottom = 28.dp),
                        modifier = Modifier.fillMaxSize(),
                    ) {
                        items(allSongs, key = { "song:${it.id}" }, contentType = { "song" }) { song ->
                            DownloadedSongRow(song) {
                                val idx = allSongs.indexOfFirst { it.id == song.id }.coerceAtLeast(0)
                                val queue = allSongs.drop(idx) + allSongs.take(idx)
                                playerConnection?.playQueue(queue, queueTitle = "Downloads")
                            }
                        }
                    }
                }
            }

            DownloadsTab.ARTISTS -> {
                if (downloadedArtists.isEmpty()) {
                    DownloadsEmptyState(
                        title = "No offline artists yet",
                        hint = "Artists with downloaded or matched songs on your phone appear here.",
                    )
                } else {
                    LazyColumn(
                        contentPadding = PaddingValues(top = 4.dp, bottom = 28.dp),
                        modifier = Modifier.fillMaxSize(),
                    ) {
                        items(downloadedArtists, key = { "artist:${it.key}" }, contentType = { "artist" }) { (artistName, entries) ->
                            Row(
                                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 9.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                AsyncImage(
                                    model =
                                        remember(entries.firstNotNullOfOrNull { it.second }) {
                                            ImageRequest.Builder(context)
                                                .data(entries.firstNotNullOfOrNull { it.second })
                                                .size(144)
                                                .crossfade(false)
                                                .build()
                                        },
                                    contentDescription = artistName,
                                    contentScale = ContentScale.Crop,
                                    modifier = Modifier.size(48.dp).clip(CircleShape).background(RowSurface),
                                )
                                Spacer(Modifier.width(12.dp))
    Column(modifier = Modifier.weight(1f)) {
                                    Text(
                                        text = artistName,
                                        color = Color.White,
                                        fontSize = 15.sp,
                                        fontWeight = FontWeight.Medium,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    Text(
                                        text = songCountLabel(entries.size),
                                        color = Muted,
                                        fontSize = 13.sp,
                                    )
                                }
                            }
                        }
                    }
                }
            }

            DownloadsTab.ALBUMS -> {
                if (downloadedAlbums.isEmpty()) {
                    DownloadsEmptyState(
                        title = "No offline albums yet",
                        hint = "Albums saved for offline listening appear here.",
                    )
                } else {
                    LazyColumn(
                        contentPadding = PaddingValues(top = 4.dp, bottom = 28.dp),
                        modifier = Modifier.fillMaxSize(),
                    ) {
                        items(downloadedAlbums, key = { "album:${it.id}" }, contentType = { "album" }) { album ->
                            DownloadedAlbumRow(album) {
                                playerConnection?.playAlbum(album.id, album.title)
                            }
                        }
                    }
                }
            }

            DownloadsTab.DEVICE -> {
                if (!scanResult.permissionGranted) {
                    DownloadsEmptyState(
                        title = "Audio access needed",
                        hint = "Tap Scan above to discover songs already downloaded on your phone.",
                    )
                } else if (unmatchedLocalFiles.isEmpty()) {
                    DownloadsEmptyState(
                        title = "All phone music matched",
                        hint = "Every readable audio file on your phone is matched to a playlist.",
                    )
                } else {
                    LazyColumn(
                        contentPadding = PaddingValues(top = 4.dp, bottom = 28.dp),
                        modifier = Modifier.fillMaxSize(),
                    ) {
                        items(unmatchedLocalFiles, key = { "device:${it.uri}" }, contentType = { "device" }) { file ->
                            LocalAudioRow(file) {
                                LocalAudioScanner.playExternalAudio(context, file)
                            }
                        }
                    }
                }
            }

            DownloadsTab.QUEUE -> {
                if (pending.isEmpty()) {
                    DownloadsEmptyState(
                        title = "Queue is clear",
                        hint = "In-app song downloads appear here while downloading.",
                    )
                } else {
                    LazyColumn(modifier = Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
                        items(pending, key = { it.song.id }) { request ->
                            DownloadQueueRow(request, manager, Modifier.animateItem())
                        }
                    }
                }
            }
        }
    }

    PopupVisibility(visible = showCancelAllDialog) {
        StorageConfirmationDialog(
            title = stringResource(Res.string.download_cancel_all),
            message = stringResource(Res.string.download_cancel_all_confirmation),
            confirmLabel = stringResource(Res.string.download_cancel_all),
            onDismiss = { showCancelAllDialog = false },
            onConfirm = {
                showCancelAllDialog = false
                manager.cancelAll()
            },
        )
    }
}

@Composable
private fun LocalAudioRow(
    file: ScannedAudioFile,
    onClick: () -> Unit,
) {
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .clickable(onClick = onClick)
                .padding(horizontal = 16.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier =
                Modifier
                    .size(48.dp)
                    .clip(RoundedCornerShape(8.dp))
                    .background(RowSurface),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = MetrolistIcons.Outlined.Download,
                contentDescription = null,
                tint = Muted,
                modifier = Modifier.size(20.dp),
            )
        }
        Spacer(Modifier.width(12.dp))
    Column(modifier = Modifier.weight(1f)) {
            Text(
                text = file.title,
                color = Color.White,
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            val subtitle =
                listOfNotNull(
                    file.artist.takeIf(String::isNotBlank),
                    file.album.takeIf(String::isNotBlank),
                ).joinToString(" · ").ifBlank { file.displayName }
            Text(
                text = subtitle,
                color = Muted,
                fontSize = 13.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun DownloadedSongRow(
    song: SongItem,
    onClick: () -> Unit,
) {
    val context = LocalContext.current
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .clickable(onClick = onClick)
                .padding(horizontal = 16.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        AsyncImage(
            model =
                remember(song.thumbnail) {
                    ImageRequest.Builder(context)
                        .data(song.thumbnail)
                        .size(144)
                        .crossfade(false)
                        .build()
                },
            contentDescription = song.title,
            contentScale = ContentScale.Crop,
            modifier = Modifier.size(48.dp).clip(RoundedCornerShape(8.dp)).background(RowSurface),
        )
        Spacer(Modifier.width(12.dp))
    Column(modifier = Modifier.weight(1f)) {
            Text(
                song.title,
                color = Color.White,
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            val artist = song.artists.joinToString(", ") { it.name }
            Text(
                artist.ifEmpty { "Unknown artist" },
                color = Muted,
                fontSize = 13.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Icon(
            MetrolistIcons.Filled.PlayArrow,
            contentDescription = "Play",
            tint = Muted,
            modifier = Modifier.size(20.dp),
        )
    }
}

@Composable
private fun DownloadedAlbumRow(
    album: AlbumItem,
    onClick: () -> Unit,
) {
    val context = LocalContext.current
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .clickable(onClick = onClick)
                .padding(horizontal = 16.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        AsyncImage(
            model =
                remember(album.thumbnail) {
                    ImageRequest.Builder(context)
                        .data(album.thumbnail)
                        .size(144)
                        .crossfade(false)
                        .build()
                },
            contentDescription = album.title,
            contentScale = ContentScale.Crop,
            modifier = Modifier.size(48.dp).clip(RoundedCornerShape(8.dp)).background(RowSurface),
        )
        Spacer(Modifier.width(12.dp))
    Column(modifier = Modifier.weight(1f)) {
            Text(
                album.title,
                color = Color.White,
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            val artist = album.artists.orEmpty().joinToString(", ") { it.name }
            Text(
                artist.ifEmpty { "Album" },
                color = Muted,
                fontSize = 13.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun DownloadsEmptyState(
    title: String,
    hint: String,
    modifier: Modifier = Modifier,
) {
    var appeared by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { appeared = true }
    val scale by animateFloatAsState(
        targetValue = if (appeared) 1f else 0.92f,
        animationSpec = MaterialTheme.motionScheme.defaultSpatialSpec<Float>(),
        label = "downloadsEmptyScale",
    )
    val contentAlpha by animateFloatAsState(
        targetValue = if (appeared) 1f else 0f,
        animationSpec = MaterialTheme.motionScheme.defaultEffectsSpec<Float>(),
        label = "downloadsEmptyAlpha",
    )
    Box(
        modifier =
            modifier
                .fillMaxSize()
                .graphicsLayer {
                    scaleX = scale
                    scaleY = scale
                    alpha = contentAlpha
                },
        contentAlignment = Alignment.Center,
    ) {
    Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            modifier = Modifier.fillMaxWidth().padding(horizontal = 32.dp),
        ) {
            Box(
                modifier = Modifier.size(64.dp).clip(CircleShape).background(RowSurface),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    MetrolistIcons.Outlined.Download,
                    contentDescription = null,
                    tint = Muted,
                    modifier = Modifier.size(28.dp),
                )
            }
            Spacer(Modifier.height(16.dp))
            Text(
                text = title,
                color = Color.White,
                fontSize = 16.sp,
                fontWeight = FontWeight.Medium,
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.height(6.dp))
            Text(
                text = hint,
                color = Muted,
                fontSize = 13.sp,
                textAlign = TextAlign.Center,
                modifier = Modifier.widthIn(max = 280.dp),
            )
        }
    }
}

@Composable
internal fun DownloadQueuePanel(
    manager: SongDownloadManager,
    onSeeAll: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val requests by manager.requests.collectAsStateWithLifecycle()
    val pending = remember(requests) { requests.pendingDownloads() }
    val scope = rememberCoroutineScope()
    if (pending.isEmpty()) return
    val failedCount = pending.count { it.state == DownloadQueueState.FAILED }
    val waitingCount = pending.size - failedCount
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        shape = MaterialTheme.shapes.medium,
        modifier = modifier.fillMaxWidth(),
    ) {
    Column(Modifier.padding(start = 16.dp, top = 12.dp, end = 4.dp, bottom = 4.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
    Column(Modifier.weight(1f)) {
                    if (waitingCount > 0) {
                        Text(
                            pluralStringResource(Res.plurals.download_queue_pending, waitingCount, waitingCount),
                            style = MaterialTheme.typography.titleSmall,
                        )
                    }
                    if (failedCount > 0) {
                        Text(
                            pluralStringResource(Res.plurals.downloads_failed_banner, failedCount, failedCount),
                            style = if (waitingCount > 0) MaterialTheme.typography.bodySmall else MaterialTheme.typography.titleSmall,
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                }
                TextButton(onClick = onSeeAll, shapes = ButtonDefaults.shapes()) { Text(stringResource(Res.string.see_all)) }
            }
            pending.take(PANEL_ROWS).forEach { DownloadQueueRow(it, manager) }
            Row(Modifier.align(Alignment.End)) {
                if (failedCount > 0) {
                    TextButton(onClick = manager::dismissFailed, shapes = ButtonDefaults.shapes()) { Text(stringResource(Res.string.dismiss)) }
                    TextButton(onClick = manager::retryFailed, shapes = ButtonDefaults.shapes()) { Text(stringResource(Res.string.retry)) }
                }
                if (pending.any { it.state.isRunnable }) {
                    TextButton(onClick = manager::pauseAll, shapes = ButtonDefaults.shapes()) { Text(stringResource(Res.string.download_pause_all)) }
                }
                if (pending.any { it.state == DownloadQueueState.PAUSED }) {
                    TextButton(onClick = manager::resumeAll, shapes = ButtonDefaults.shapes()) { Text(stringResource(Res.string.download_resume_all)) }
                }
            }
        }
    }
}

@Composable
private fun DownloadQueueRow(
    request: DownloadRequest,
    manager: SongDownloadManager,
    modifier: Modifier = Modifier,
) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = modifier.fillMaxWidth().padding(vertical = 8.dp),
    ) {
    Column(Modifier.weight(1f)) {
            Text(
                request.song.title,
                color = Color.White,
                style = MaterialTheme.typography.bodyMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            val statusText =
                when (request.state) {
                    DownloadQueueState.RUNNING -> stringResource(Res.string.downloading)
                    DownloadQueueState.QUEUED -> stringResource(Res.string.queued)
                    DownloadQueueState.PAUSED -> stringResource(Res.string.download_paused)
                    DownloadQueueState.FAILED ->
                        request.lastError?.takeIf(String::isNotBlank) ?: stringResource(Res.string.download_error_generic)
                    DownloadQueueState.COMPLETED,
                    DownloadQueueState.CANCELLED -> ""
                    else -> stringResource(Res.string.downloading)
                }
            Text(
                statusText,
                style = MaterialTheme.typography.bodySmall,
                color = if (request.state == DownloadQueueState.FAILED) MaterialTheme.colorScheme.error else Muted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (request.state == DownloadQueueState.RUNNING) {
                val frac = request.totalBytes?.takeIf { it > 0L }?.let { request.downloadedBytes.toFloat() / it.toFloat() }?.coerceIn(0f, 1f) ?: 0f
                LinearWavyProgressIndicator(
                    progress = { frac },
                    modifier = Modifier.fillMaxWidth().padding(top = 6.dp),
                )
            }
        }
        when (request.state) {
            DownloadQueueState.RUNNING, DownloadQueueState.QUEUED -> {
                IconButton(onClick = { manager.pause(request.song.id) }, shapes = IconButtonDefaults.shapes()) {
                    Icon(MetrolistIcons.Filled.Pause, stringResource(Res.string.pause), tint = Color.White)
                }
            }
            DownloadQueueState.PAUSED -> {
                IconButton(onClick = { manager.resume(request.song.id) }, shapes = IconButtonDefaults.shapes()) {
                    Icon(MetrolistIcons.Filled.PlayArrow, stringResource(Res.string.continue_action), tint = Color.White)
                }
            }
            DownloadQueueState.FAILED -> {
                IconButton(onClick = { manager.retryFailed(request.song.id) }, shapes = IconButtonDefaults.shapes()) {
                    Icon(MetrolistIcons.Default.Refresh, stringResource(Res.string.retry), tint = Color.White)
                }
            }
            DownloadQueueState.COMPLETED -> Unit
            else -> Unit
        }
        IconButton(onClick = { manager.cancel(request.song) }, shapes = IconButtonDefaults.shapes()) {
            Icon(MetrolistIcons.Default.Close, stringResource(Res.string.remove), tint = Muted)
        }
    }
}

private fun List<DownloadRequest>.pendingDownloads(): List<DownloadRequest> =
    filter { it.state != DownloadQueueState.COMPLETED }

private fun playlistTotalCount(text: String?): Int {
    if (text.isNullOrBlank()) return 0
    return Regex("""\d+""").find(text.replace(",", ""))?.value?.toIntOrNull() ?: 0
}

private fun songCountLabel(count: Int): String = if (count == 1) "1 song" else "$count songs"

private const val PANEL_ROWS = 3
