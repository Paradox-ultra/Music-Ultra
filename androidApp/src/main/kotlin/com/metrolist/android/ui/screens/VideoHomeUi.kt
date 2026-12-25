package com.metrolist.android.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import com.metrolist.shared.model.SongItem
import com.metrolist.shared.model.YTItem
import com.metrolist.shared.ui.icons.MetrolistIcons
import java.util.Calendar

private val CardSurface = Color(0xFF181818)
private val CardHighlight = Color(0xFF222222)
private val MutedText = Color(0xFFA7A7A7)

@Composable
internal fun VideoHomeShowcase(
    songs: List<SongItem>,
    onPlaySong: (SongItem) -> Unit,
    onMenuItem: (YTItem) -> Unit,
    modifier: Modifier = Modifier,
) {
    if (songs.isEmpty()) return
    val greeting =
        remember {
            val hour = Calendar.getInstance().get(Calendar.HOUR_OF_DAY)
            when {
                hour < 12 -> "Good morning"
                hour < 18 -> "Good afternoon"
                else -> "Good evening"
            }
        }
    val carouselSongs = remember(songs) { songs.distinctBy { it.id }.take(8) }
    val featured = remember(carouselSongs) { carouselSongs.firstOrNull() }
    val listeningRows = remember(songs) { songs.distinctBy { it.id }.drop(1).take(4) }

    Column(
        modifier =
            modifier
                .fillMaxWidth()
                .background(
                    Brush.verticalGradient(
                        colors = listOf(Color(0xFF1D1D1D), Color(0xFF121212), Color.Transparent),
                    ),
                )
                .padding(top = 12.dp, bottom = 12.dp),
    ) {
        // 1. Time-aware Greeting Header
        Column(modifier = Modifier.padding(horizontal = 16.dp)) {
            Text(
                text = greeting,
                color = Color.White,
                fontSize = 28.sp,
                fontWeight = FontWeight.Light,
                letterSpacing = (-0.5).sp,
                maxLines = 1,
            )
            Text(
                text = "Pick up where you left off",
                color = MutedText,
                fontSize = 15.sp,
                fontWeight = FontWeight.Normal,
                modifier = Modifier.padding(top = 2.dp),
            )
        }

        Spacer(Modifier.height(16.dp))

        // 2. Swipeable Big Rounded-Square Cover Cards
        LazyRow(
            contentPadding = PaddingValues(horizontal = 16.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            items(carouselSongs, key = { it.id }) { song ->
                Column(
                    modifier =
                        Modifier
                            .width(142.dp)
                            .clip(RoundedCornerShape(12.dp))
                            .clickable { onPlaySong(song) },
                ) {
                    AsyncImage(
                        model = song.thumbnail,
                        contentDescription = song.title,
                        contentScale = ContentScale.Crop,
                        modifier =
                            Modifier
                                .size(142.dp)
                                .clip(RoundedCornerShape(12.dp))
                                .background(CardHighlight),
                    )
                    Spacer(Modifier.height(8.dp))
                    Text(
                        text = song.title,
                        color = Color.White,
                        fontSize = 14.sp,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    val artist = song.artists.joinToString(", ") { it.name }
                    if (artist.isNotEmpty()) {
                        Text(
                            text = artist,
                            color = MutedText,
                            fontSize = 12.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        }

        // 3. Featured Inline Action Card ("Pick up next")
        if (featured != null) {
            Spacer(Modifier.height(22.dp))
            Text(
                text = "Pick up next",
                color = Color.White,
                fontSize = 20.sp,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 2.dp),
            )
            Spacer(Modifier.height(8.dp))
            Surface(
                color = CardSurface,
                shape = RoundedCornerShape(16.dp),
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp)
                        .clickable { onPlaySong(featured) },
            ) {
                Row(
                    modifier = Modifier.padding(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    AsyncImage(
                        model = featured.thumbnail,
                        contentDescription = featured.title,
                        contentScale = ContentScale.Crop,
                        modifier =
                            Modifier
                                .size(92.dp)
                                .clip(RoundedCornerShape(10.dp))
                                .background(CardHighlight),
                    )
                    Spacer(Modifier.width(12.dp))
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = featured.title,
                            color = Color.White,
                            fontSize = 16.sp,
                            fontWeight = FontWeight.SemiBold,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        val artist = featured.artists.joinToString(", ") { it.name }
                        if (artist.isNotEmpty()) {
                            Text(
                                text = artist,
                                color = MutedText,
                                fontSize = 13.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.padding(top = 2.dp),
                            )
                        }
                        Spacer(Modifier.height(10.dp))
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            IconButton(
                                onClick = { onMenuItem(featured) },
                                modifier =
                                    Modifier
                                        .size(34.dp)
                                        .clip(CircleShape)
                                        .background(CardHighlight),
                            ) {
                                Icon(
                                    imageVector = MetrolistIcons.Default.MoreVert,
                                    contentDescription = "More options",
                                    tint = Color.White,
                                    modifier = Modifier.size(18.dp),
                                )
                            }
                            Spacer(Modifier.weight(1f))
                            Surface(
                                color = Color.White,
                                shape = RoundedCornerShape(999.dp),
                                modifier = Modifier.clickable { onPlaySong(featured) },
                            ) {
                                Row(
                                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Icon(
                                        imageVector = MetrolistIcons.Filled.PlayArrow,
                                        contentDescription = "Play",
                                        tint = Color.Black,
                                        modifier = Modifier.size(18.dp),
                                    )
                                    Spacer(Modifier.width(4.dp))
                                    Text(
                                        text = "Play",
                                        color = Color.Black,
                                        fontSize = 13.sp,
                                        fontWeight = FontWeight.SemiBold,
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }

        // 4. Calm Grouped "Start listening" Card
        if (listeningRows.isNotEmpty()) {
            Spacer(Modifier.height(22.dp))
            Text(
                text = "Jump into a session based on your tastes",
                color = MutedText,
                fontSize = 12.sp,
                modifier = Modifier.padding(horizontal = 16.dp),
            )
            Text(
                text = "Start listening",
                color = Color.White,
                fontSize = 20.sp,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 2.dp),
            )
            Spacer(Modifier.height(8.dp))
            Surface(
                color = CardSurface,
                shape = RoundedCornerShape(18.dp),
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            ) {
                Column(modifier = Modifier.padding(vertical = 6.dp)) {
                    listeningRows.forEachIndexed { index, song ->
                        Row(
                            modifier =
                                Modifier
                                    .fillMaxWidth()
                                    .clickable { onPlaySong(song) }
                                    .padding(horizontal = 12.dp, vertical = 8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            AsyncImage(
                                model = song.thumbnail,
                                contentDescription = song.title,
                                contentScale = ContentScale.Crop,
                                modifier =
                                    Modifier
                                        .size(50.dp)
                                        .clip(RoundedCornerShape(8.dp))
                                        .background(CardHighlight),
                            )
                            Spacer(Modifier.width(12.dp))
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = song.title,
                                    color = Color.White,
                                    fontSize = 15.sp,
                                    fontWeight = FontWeight.Medium,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                val artist = song.artists.joinToString(", ") { it.name }
                                if (artist.isNotEmpty()) {
                                    Text(
                                        text = artist,
                                        color = MutedText,
                                        fontSize = 13.sp,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                            }
                            IconButton(
                                onClick = { onMenuItem(song) },
                                modifier = Modifier.size(36.dp),
                            ) {
                                Icon(
                                    imageVector = MetrolistIcons.Default.MoreVert,
                                    contentDescription = "More options",
                                    tint = MutedText,
                                    modifier = Modifier.size(20.dp),
                                )
                            }
                        }
                        if (index < listeningRows.lastIndex) {
                            Box(
                                modifier =
                                    Modifier
                                        .fillMaxWidth()
                                        .padding(start = 74.dp, end = 12.dp)
                                        .height(0.5.dp)
                                        .background(Color(0x1FFFFFFF)),
                            )
                        }
                    }
                }
            }
        }
    }
}
