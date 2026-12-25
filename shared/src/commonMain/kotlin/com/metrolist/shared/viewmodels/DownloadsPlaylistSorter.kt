package com.metrolist.shared.viewmodels

import com.metrolist.shared.model.PlaylistItem
import com.metrolist.shared.model.parseDisplayCount

/**
 * Deterministic, display-only sorting for downloaded playlists (Priority 0):
 * 1. Playlists with >= 1 downloaded song always appear above playlists with 0 downloaded songs.
 * 2. Among downloaded playlists, sort by downloadedCount descending.
 * 3. Tie-breaker: total playlist song count descending.
 * 4. Zero-download playlists appear at the bottom, sorted by total song count descending.
 * 5. Equal ranking values preserve original relative order (stable sort).
 */
object DownloadsPlaylistSorter {
    data class RankedPlaylist(
        val playlist: PlaylistItem,
        val downloadedCount: Int,
        val totalCount: Int,
        val originalIndex: Int,
    )

    private val comparator =
        compareBy<RankedPlaylist> { if (it.downloadedCount > 0) 0 else 1 }
            .thenByDescending { it.downloadedCount }
            .thenByDescending { it.totalCount }
            .thenBy { it.originalIndex }

    fun downloadedCountFor(
        playlist: PlaylistItem,
        downloadedCollectionSongIds: Map<String, List<String>>,
    ): Int {
        val rawId = playlist.id
        val normalized = rawId.removePrefix("VL")
        val ids =
            downloadedCollectionSongIds["playlist:$rawId"]
                ?: downloadedCollectionSongIds["playlist:$normalized"]
                ?: downloadedCollectionSongIds[rawId]
                ?: downloadedCollectionSongIds[normalized]
                ?: emptyList()
        return ids.asSequence().filter(String::isNotBlank).distinct().count()
    }

    fun sortPlaylists(
        playlists: List<PlaylistItem>,
        downloadedCollectionSongIds: Map<String, List<String>>,
    ): List<PlaylistItem> =
        playlists
            .mapIndexed { index, playlist ->
                val downloaded = downloadedCountFor(playlist, downloadedCollectionSongIds)
                val total = parseDisplayCount(playlist.songCount)?.coerceAtLeast(0) ?: 0
                RankedPlaylist(
                    playlist = playlist,
                    downloadedCount = downloaded,
                    totalCount = total,
                    originalIndex = index,
                )
            }.sortedWith(comparator)
            .map { it.playlist }
}
