package com.metrolist.android.ui.screens

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.widget.Toast
import com.metrolist.android.utils.startActivitySafely

/**
 * Redirects playlist downloads from Music Ultra directly into YouTube Ultra (app.paradox.youtube),
 * passing the playlist URL and the user's chosen format (audio or video).
 */
object YouTubeUltraRedirect {
    const val YOUTUBE_ULTRA_PACKAGE = "app.paradox.youtube"
    const val DOWNLOAD_ACTIVITY = "paradox.dl.DownloadActivity"

    fun playlistUrl(rawPlaylistId: String): String {
        val clean = rawPlaylistId.removePrefix("VL")
        return "https://www.youtube.com/playlist?list=$clean"
    }

    fun isInstalled(context: Context): Boolean =
        runCatching {
            context.packageManager.getPackageInfo(YOUTUBE_ULTRA_PACKAGE, 0)
        }.isSuccess

    fun openPlaylistDownload(
        context: Context,
        playlistId: String,
        playlistTitle: String,
        mode: String, // "audio" or "video"
    ): Boolean {
        val url = playlistUrl(playlistId)
        val downloadIntent =
            Intent(Intent.ACTION_SEND).apply {
                type = "text/plain"
                putExtra(Intent.EXTRA_TEXT, url)
                putExtra(Intent.EXTRA_SUBJECT, playlistTitle)
                putExtra("ultra_download_mode", mode)
                putExtra("format", mode)
                putExtra("audio_only", mode == "audio")
                component = ComponentName(YOUTUBE_ULTRA_PACKAGE, DOWNLOAD_ACTIVITY)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
        if (runCatching { context.startActivity(downloadIntent) }.isSuccess) return true

        val viewIntent =
            Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
                setPackage(YOUTUBE_ULTRA_PACKAGE)
                putExtra("ultra_download_mode", mode)
                putExtra("audio_only", mode == "audio")
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
        if (runCatching { context.startActivity(viewIntent) }.isSuccess) return true

        val fallback =
            Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
        val opened = context.startActivitySafely(fallback)
        if (!opened) {
            Toast.makeText(context, "YouTube Ultra is not installed", Toast.LENGTH_SHORT).show()
        }
        return opened
    }
}
