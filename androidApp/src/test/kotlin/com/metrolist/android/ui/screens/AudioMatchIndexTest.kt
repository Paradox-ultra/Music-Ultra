package com.metrolist.android.ui.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AudioMatchIndexTest {
    @Test
    fun matchesExactBracketIdAndSuffixId() {
        val index =
            AudioMatchIndex(
                listOf(CatalogTrack("dQw4w9WgXcQ", "Never Gonna Give You Up", "Rick Astley")),
            )
        assertEquals(
            "dQw4w9WgXcQ",
            index.match("Track [dQw4w9WgXcQ].m4a", "Wrong Title", "Wrong Artist"),
        )
        assertEquals(
            "dQw4w9WgXcQ",
            index.match("Track_dQw4w9WgXcQ.m4a", "Track", "Rick Astley"),
        )
    }

    @Test
    fun matchesTopicArtistRoleMismatchOnlyInPlaylistScope() {
        val index =
            AudioMatchIndex(
                listOf(
                    CatalogTrack("id_mehrama", "Mehrama", "Pritam"),
                    CatalogTrack("id_baatein", "Baatein Ye Kabhi Na", "Arijit Singh"),
                    CatalogTrack("id_khamoshiyan", "Khamoshiyan", "Arijit Singh"),
                ),
            )
        // Global scope rejects mismatched composer vs singer.
        assertNull(
            index.match(
                "Mehrama (From _Love Aaj Kal_).m4a",
                "Mehrama (From \"Love Aaj Kal\")",
                "Darshan Raval - Topic",
                playlistScoped = false,
            ),
        )
        // Playlist scope matches cleanly when base title is unique in the playlist.
        assertEquals(
            "id_mehrama",
            index.match(
                "Mehrama (From _Love Aaj Kal_).m4a",
                "Mehrama (From \"Love Aaj Kal\")",
                "Darshan Raval - Topic",
                playlistScoped = true,
            ),
        )
        assertEquals(
            "id_baatein",
            index.match(
                "Baatein Ye Kabhi Na (Male).m4a",
                "Baatein Ye Kabhi Na (Male)",
                "Jeet Ganguly - Topic",
                playlistScoped = true,
            ),
        )
        assertEquals(
            "id_khamoshiyan",
            index.match(
                "Khamoshiyan (From _Khamoshiyan_).m4a",
                "Khamoshiyan (From \"Khamoshiyan\")",
                "Jeet Ganguly - Topic",
                playlistScoped = true,
            ),
        )
    }

    @Test
    fun rejectsVersionMismatchEvenInPlaylistScope() {
        val index = AudioMatchIndex(listOf(CatalogTrack("orig1", "Khamoshiyan", "Arijit Singh")))
        assertNull(
            index.match(
                "Khamoshiyan (Slowed + Reverb).m4a",
                "Khamoshiyan (Slowed + Reverb)",
                "Arijit Singh - Topic",
                playlistScoped = true,
            ),
        )
        assertNull(
            index.match(
                "Khamoshiyan (Live).m4a",
                "Khamoshiyan (Live)",
                "Arijit Singh",
                playlistScoped = true,
            ),
        )
    }

    @Test
    fun stripsDuplicateCountersAndMatchesCleanly() {
        val index = AudioMatchIndex(listOf(CatalogTrack("s1", "Tera Mera Rishta (Original Version)", "Pritam")))
        assertEquals(
            "s1",
            index.match(
                "Tera Mera Rishta (Original Version) (1).m4a",
                "Tera Mera Rishta (Original Version)",
                "Pritam - Topic",
            ),
        )
    }

    @Test
    fun sameTitleDifferentArtistsDoesNotFalselyMatchGlobally() {
        val index =
            AudioMatchIndex(
                listOf(
                    CatalogTrack("a1", "Home", "Artist One"),
                    CatalogTrack("a2", "Home", "Artist Two"),
                ),
            )
        assertNull(index.match("Home.m4a", "Home", "Artist Three", playlistScoped = false))
        assertEquals("a2", index.match("Home.m4a", "Home", "Artist Two", playlistScoped = false))
    }
}
