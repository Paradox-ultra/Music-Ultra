package com.metrolist.shared.ui.components.images

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.repeatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.delay

private const val SHIMMER_DELAY_MS = 120L

@Composable
internal fun ImageLoadingPlaceholder(
    modifier: Modifier = Modifier,
    animated: Boolean = true,
) {
    // Static placeholder keeps Library/Home scrolling smooth (avoids per-tile shimmer Animatable + Brush allocation).
    val base = MaterialTheme.colorScheme.surfaceContainerHigh
    Box(modifier = modifier.clearAndSetSemantics { }.background(base))
}
