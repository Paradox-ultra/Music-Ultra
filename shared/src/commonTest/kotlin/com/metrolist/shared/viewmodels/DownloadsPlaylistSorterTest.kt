package com.metrolist.shared.viewmodels

import com.metrolist.shared.model.PlaylistItem
import kotlin.test.Test
import kotlin.test.assertEquals

class DownloadsPlaylistSorterTest {
    private fun playlist(
        id: String,
        title: String,
        songCount: Int,
    ) = PlaylistItem(
        id = id,
        title = title,
        author = null,
        songCount = songCount.toString(),
        thumbnail = null,
        playEndpoint = null,
        shuffleEndpoint = null,
        radioEndpoint = null,
    )

    private fun ids(n: Int): List<String> = (1..n).map { "song_$it" }

    @Test
    fun matchesMasterPromptExampleOrder() {
        val playlists =
            listOf(
                playlist("A", "Playlist A", 80),
                playlist("B", "Playlist B", 30),
                playlist("C", "Playlist C", 120),
                playlist("D", "Playlist D", 60),
                playlist("E", "Playlist E", 200),
                playlist("F", "Playlist F", 20),
            )
        val downloads =
            mapOf(
                "playlist:A" to ids(12),
                "playlist:C" to ids(35),
                "playlist:D" to ids(12),
                "playlist:F" to ids(4),
            )
        val sorted = DownloadsPlaylistSorter.sortPlaylists(playlists, downloads).map { it.title }
        assertEquals(
            listOf("Playlist C", "Playlist A", "Playlist D", "Playlist F", "Playlist E", "Playlist B"),
            sorted,
        )
    }

    @Test
    fun oneDownloadedAlwaysAboveZeroDownloaded() {
        val playlists =
            listOf(
                playlist("zero", "Huge Zero", 5000),
                playlist("one", "Tiny One", 1),
            )
        val downloads = mapOf("playlist:one" to listOf("s1"))
        val sorted = DownloadsPlaylistSorter.sortPlaylists(playlists, downloads).map { it.title }
        assertEquals(listOf("Tiny One", "Huge Zero"), sorted)
    }

    @Test
    fun deduplicatesSongIdsAndPreservesStableOrderOnTies() {
        val playlists =
            listOf(
                playlist("z1", "Zero First", 50),
                playlist("d1", "Two First", 10),
                playlist("d2", "Two Second", 10),
                playlist("z2", "Zero Second", 50),
            )
        val downloads =
            mapOf(
                "playlist:d1" to listOf("a", "a", "b"),
                "playlist:d2" to listOf("c", "d"),
            )
        val sorted = DownloadsPlaylistSorter.sortPlaylists(playlists, downloads).map { it.title }
        assertEquals(listOf("Two First", "Two Second", "Zero First", "Zero Second"), sorted)
    }
}
