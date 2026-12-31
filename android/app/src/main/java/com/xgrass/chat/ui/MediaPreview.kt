package com.xgrass.chat.ui

import android.app.Activity
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.graphics.Color as AndroidColor
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Replay
import androidx.compose.material.icons.outlined.ChevronLeft
import androidx.compose.material.icons.outlined.Fullscreen
import androidx.compose.material.icons.outlined.FullscreenExit
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.LockOpen
import androidx.compose.material.icons.outlined.MusicNote
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.hls.HlsMediaSource
import androidx.media3.exoplayer.source.ProgressiveMediaSource
import androidx.media3.ui.PlayerView
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.PreparedPreview
import com.xgrass.chat.data.PreviewSource
import com.xgrass.chat.ui.components.ErrorBanner
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlin.math.max

private val PLAYBACK_RATES = listOf(0.5f, 0.75f, 1f, 1.25f, 1.5f, 2f)

@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
@Composable
internal fun MediaPreview(
    container: AppContainer,
    request: PreviewRequest,
    prepared: PreparedPreview,
    fullscreen: Boolean,
    setFullscreen: (Boolean) -> Unit,
    onBack: () -> Unit,
    onShare: () -> Unit,
) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val isVideo = prepared.kind == "video"
    val stream = remember(prepared) { container.previewRepository.mediaStream(request.source) }
    var errorText by remember(prepared) { mutableStateOf<String?>(null) }
    var position by remember(prepared) { mutableLongStateOf(0L) }
    var duration by remember(prepared) { mutableLongStateOf(0L) }
    var playing by remember(prepared) { mutableStateOf(false) }
    var ended by remember(prepared) { mutableStateOf(false) }
    var buffering by remember(prepared) { mutableStateOf(true) }
    var showControls by remember(prepared) { mutableStateOf(true) }
    var locked by remember(prepared) { mutableStateOf(false) }
    var speed by remember(prepared) { mutableFloatStateOf(1f) }
    var speedMenu by remember { mutableStateOf(false) }
    var hud by remember { mutableStateOf<String?>(null) }
    var dragStartX by remember { mutableFloatStateOf(0f) }
    val en = LocalAppLocale.current == "en"
    val landscape = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE

    if (stream == null) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            ErrorBanner("无法获取媒体地址或节点连接已断开")
        }
        return
    }

    val player = remember(prepared) {
        ExoPlayer.Builder(context).build().apply { repeatMode = Player.REPEAT_MODE_OFF }
    }
    DisposableEffect(player) {
        onDispose { runCatching { player.release() } }
    }
    LaunchedEffect(player, stream) {
        runCatching {
            val isHls = (isVideo || prepared.kind == "audio") && request.source is PreviewSource.NodeFile
            val itemBuilder = MediaItem.Builder().setUri(stream.url)
            if (isHls) itemBuilder.setMimeType(MimeTypes.APPLICATION_M3U8)
            else if (stream.mime.isNotBlank()) itemBuilder.setMimeType(stream.mime)
            val mediaSource = if (isHls) {
                HlsMediaSource.Factory(stream.dataSourceFactory).createMediaSource(itemBuilder.build())
            } else {
                ProgressiveMediaSource.Factory(stream.dataSourceFactory).createMediaSource(itemBuilder.build())
            }
            player.setMediaSource(mediaSource)
            player.prepare()
            player.playWhenReady = false
        }.onFailure { errorText = it.message ?: "无法准备播放器" }
    }
    DisposableEffect(player) {
        val listener = object : Player.Listener {
            override fun onPlayerError(error: PlaybackException) {
                errorText = describePlaybackError(error)
            }
            override fun onPlaybackStateChanged(state: Int) {
                if (state == Player.STATE_ENDED) ended = true
                buffering = state == Player.STATE_BUFFERING
                if (state == Player.STATE_READY) {
                    errorText = null
                    buffering = false
                    duration = player.duration.coerceAtLeast(0)
                }
            }
            override fun onIsPlayingChanged(isPlaying: Boolean) {
                playing = isPlaying
            }
        }
        player.addListener(listener)
        onDispose { player.removeListener(listener) }
    }
    LaunchedEffect(player) {
        while (isActive) {
            position = player.currentPosition.coerceAtLeast(0)
            val d = player.duration
            if (d > 0) duration = d
            delay(250)
        }
    }
    LaunchedEffect(showControls, playing, locked, isVideo) {
        if (!isVideo || !showControls || !playing || locked) return@LaunchedEffect
        delay(3_000)
        showControls = false
    }
    DisposableEffect(fullscreen, isVideo) {
        val activity = context as? Activity
        if (activity != null && isVideo) {
            val window = activity.window
            val controller = WindowCompat.getInsetsController(window, window.decorView)
            if (fullscreen) {
                activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                controller.hide(WindowInsetsCompat.Type.systemBars())
                controller.systemBarsBehavior =
                    WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            } else {
                activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
                controller.show(WindowInsetsCompat.Type.systemBars())
            }
        }
        onDispose {
            val restoreActivity = context as? Activity
            restoreActivity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
            val restore = restoreActivity?.window
            if (restore != null) {
                WindowCompat.getInsetsController(restore, restore.decorView)
                    .show(WindowInsetsCompat.Type.systemBars())
            }
        }
    }

    fun togglePlay() {
        if (ended) {
            player.seekTo(0)
            ended = false
        }
        if (player.isPlaying) player.pause() else player.play()
        showControls = true
    }

    fun seekBy(deltaMs: Long) {
        val next = (player.currentPosition + deltaMs).coerceIn(0L, max(0L, duration))
        player.seekTo(next)
        position = next
        ended = false
        hud = "${if (deltaMs < 0) "" else "+"}${deltaMs / 1000}s"
    }

    fun applySpeed(next: Float) {
        speed = next
        player.setPlaybackSpeed(next)
        speedMenu = false
        hud = "${next}x"
    }

    val sliderColors = SliderDefaults.colors(
        thumbColor = c.blue,
        activeTrackColor = c.blue,
        inactiveTrackColor = c.text.copy(alpha = 0.28f),
    )

    Box(Modifier.fillMaxSize().background(c.bg)) {
        if (isVideo) {
            AndroidView(
                modifier = Modifier.fillMaxSize(),
                factory = { ctx ->
                    PlayerView(ctx).apply {
                        useController = false
                        setShutterBackgroundColor(AndroidColor.BLACK)
                        setBackgroundColor(AndroidColor.BLACK)
                        this.player = player
                    }
                },
                update = { it.player = player },
            )
        } else {
            Column(
                Modifier.align(Alignment.Center).padding(horizontal = 28.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Box(
                    Modifier.size(220.dp).background(c.blueSoft, RoundedCornerShape(28.dp)),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(Icons.Outlined.MusicNote, null, tint = c.blue, modifier = Modifier.size(72.dp))
                }
                Spacer(Modifier.height(20.dp))
                Text(
                    prepared.displayName,
                    color = c.text,
                    fontWeight = FontWeight.SemiBold,
                    fontSize = 16.sp,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    textAlign = TextAlign.Center,
                )
            }
        }

        if (buffering && errorText == null) {
            CircularProgressIndicator(
                modifier = Modifier.align(Alignment.Center).size(28.dp),
                color = c.text,
                strokeWidth = 2.dp,
            )
        }

        if (isVideo) {
            Box(
                Modifier.fillMaxSize()
                    .pointerInput(locked, speed) {
                        if (locked) return@pointerInput
                        detectTapGestures(
                            onTap = { showControls = !showControls },
                            onDoubleTap = { offset ->
                                val left = offset.x < size.width / 2f
                                seekBy(if (left) -10_000L else 10_000L)
                            },
                            onPress = {
                                var boosted = false
                                coroutineScope {
                                    val booster = launch {
                                        delay(450)
                                        boosted = true
                                        player.setPlaybackSpeed(2f)
                                        hud = "2.0x"
                                    }
                                    try {
                                        tryAwaitRelease()
                                    } finally {
                                        booster.cancel()
                                        if (boosted) {
                                            player.setPlaybackSpeed(speed)
                                            hud = null
                                        }
                                    }
                                }
                            },
                        )
                    }
                    .pointerInput(locked) {
                        if (locked) return@pointerInput
                        detectVerticalDragGestures(
                            onDragStart = { offset -> dragStartX = offset.x },
                            onVerticalDrag = { _, amount ->
                                if (dragStartX < 48f) return@detectVerticalDragGestures
                                val frac = (-amount / size.height).coerceIn(-0.08f, 0.08f)
                                val activity = context as? Activity
                                if (dragStartX < size.width * 0.42f && activity != null) {
                                    val attrs = activity.window.attributes
                                    val currentBright =
                                        if (attrs.screenBrightness < 0f) 0.5f else attrs.screenBrightness
                                    val next = (currentBright + frac).coerceIn(0.05f, 1f)
                                    activity.window.attributes = attrs.apply { screenBrightness = next }
                                    hud = if (en) "Brightness ${(next * 100).toInt()}%" else "亮度 ${(next * 100).toInt()}%"
                                } else if (dragStartX > size.width * 0.58f) {
                                    val next = (player.volume + frac).coerceIn(0f, 1f)
                                    player.volume = next
                                    hud = if (en) "Volume ${(next * 100).toInt()}%" else "音量 ${(next * 100).toInt()}%"
                                }
                            },
                        )
                    },
            ) {}
        }

        if (hud != null) {
            Text(
                hud!!,
                color = c.text,
                modifier = Modifier.align(Alignment.Center)
                    .background(c.surface.copy(alpha = 0.86f), RoundedCornerShape(10.dp))
                    .padding(horizontal = 14.dp, vertical = 8.dp),
            )
        }

        val chromeVisible = !isVideo || showControls || !playing || locked
        if (chromeVisible) {
            if (!locked) {
                Row(
                    Modifier.align(Alignment.TopStart).fillMaxWidth().safeDrawingPadding()
                        .background(
                            androidx.compose.ui.graphics.Brush.verticalGradient(
                                listOf(c.bg.copy(alpha = 0.72f), androidx.compose.ui.graphics.Color.Transparent),
                            ),
                        )
                        .padding(horizontal = 4.dp, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    IconButton(onClick = onBack, modifier = Modifier.size(44.dp)) {
                        Icon(Icons.Outlined.ChevronLeft, if (en) "Back" else "返回", tint = c.text)
                    }
                    Text(
                        prepared.displayName,
                        color = c.text,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 14.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    IconButton(onClick = onShare, modifier = Modifier.size(44.dp)) {
                        Icon(Icons.Outlined.Share, if (en) "Share" else "分享", tint = c.text)
                    }
                }
            }

            if (isVideo && (landscape || fullscreen)) {
                IconButton(
                    onClick = {
                        locked = !locked
                        showControls = true
                    },
                    modifier = Modifier.align(Alignment.CenterEnd).padding(end = 12.dp)
                        .background(c.surface.copy(alpha = 0.72f), CircleShape),
                ) {
                    Icon(
                        if (locked) Icons.Outlined.Lock else Icons.Outlined.LockOpen,
                        if (locked) (if (en) "Unlock" else "解锁") else (if (en) "Lock" else "锁定"),
                        tint = c.text,
                    )
                }
            }

            if (!locked && isVideo && !playing) {
                IconButton(
                    onClick = { togglePlay() },
                    modifier = Modifier.align(Alignment.Center).size(64.dp)
                        .background(c.surface.copy(alpha = 0.82f), CircleShape),
                ) {
                    Icon(
                        if (ended) Icons.Filled.Replay else Icons.Filled.PlayArrow,
                        if (ended) (if (en) "Replay" else "重播") else (if (en) "Play" else "播放"),
                        tint = c.text,
                        modifier = Modifier.size(36.dp),
                    )
                }
            }

            Column(
                Modifier.align(Alignment.BottomCenter).fillMaxWidth()
                    .background(
                        androidx.compose.ui.graphics.Brush.verticalGradient(
                            listOf(androidx.compose.ui.graphics.Color.Transparent, c.bg.copy(alpha = 0.82f)),
                        ),
                    )
                    .padding(horizontal = 16.dp, vertical = 10.dp),
            ) {
                if (isVideo) {
                    Text(
                        "${formatPlayerTime(position)} / ${formatPlayerTime(duration)}",
                        color = c.text,
                        fontSize = 12.sp,
                    )
                    Slider(
                        value = if (duration > 0) position.coerceIn(0, duration).toFloat() else 0f,
                        onValueChange = { value ->
                            player.seekTo(value.toLong())
                            position = value.toLong()
                            ended = false
                            showControls = true
                        },
                        valueRange = 0f..max(1L, duration).toFloat(),
                        enabled = duration > 0,
                        colors = sliderColors,
                    )
                } else {
                    Slider(
                        value = if (duration > 0) position.coerceIn(0, duration).toFloat() else 0f,
                        onValueChange = { value ->
                            player.seekTo(value.toLong())
                            position = value.toLong()
                            ended = false
                        },
                        valueRange = 0f..max(1L, duration).toFloat(),
                        enabled = duration > 0,
                        colors = sliderColors,
                    )
                    Row(Modifier.fillMaxWidth()) {
                        Text(formatPlayerTime(position), color = c.tertiary, fontSize = 12.sp)
                        Spacer(Modifier.weight(1f))
                        Text(formatPlayerTime(duration), color = c.tertiary, fontSize = 12.sp)
                    }
                }
                if (!locked) {
                    Row(
                        Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = if (isVideo) Arrangement.SpaceBetween else Arrangement.Center,
                    ) {
                        if (!isVideo) {
                            TextButton(
                                onClick = { seekBy(-15_000L) },
                                modifier = Modifier.size(48.dp).semantics {
                                    contentDescription = if (en) "Skip back 15 seconds" else "快退 15 秒"
                                },
                            ) {
                                Text("-15", color = c.text, fontWeight = FontWeight.SemiBold)
                            }
                        }
                        IconButton(onClick = { togglePlay() }, modifier = Modifier.size(52.dp)) {
                            Icon(
                                if (playing) Icons.Filled.Pause else if (ended) Icons.Filled.Replay else Icons.Filled.PlayArrow,
                                if (playing) (if (en) "Pause" else "暂停") else if (ended) (if (en) "Replay" else "重播") else (if (en) "Play" else "播放"),
                                tint = c.text,
                            )
                        }
                        if (!isVideo) {
                            TextButton(
                                onClick = { seekBy(15_000L) },
                                modifier = Modifier.size(48.dp).semantics {
                                    contentDescription = if (en) "Skip forward 15 seconds" else "快进 15 秒"
                                },
                            ) {
                                Text("+15", color = c.text, fontWeight = FontWeight.SemiBold)
                            }
                        }
                        Box {
                            TextButton(onClick = { speedMenu = true }) {
                                Text(
                                    if (speed == 1f) (if (en) "Speed" else "倍速") else "${speed}x",
                                    color = c.blue,
                                )
                            }
                            DropdownMenu(expanded = speedMenu, onDismissRequest = { speedMenu = false }) {
                                PLAYBACK_RATES.forEach { rate ->
                                    DropdownMenuItem(
                                        text = { Text(if (rate == 1f) (if (en) "Normal" else "正常") else "${rate}x") },
                                        onClick = { applySpeed(rate) },
                                    )
                                }
                            }
                        }
                        if (isVideo) {
                            val label = if (fullscreen) (if (en) "Exit full screen" else "退出全屏") else (if (en) "Full screen" else "全屏")
                            IconButton(onClick = { setFullscreen(!fullscreen) }, modifier = Modifier.size(44.dp)) {
                                Icon(
                                    if (fullscreen) Icons.Outlined.FullscreenExit else Icons.Outlined.Fullscreen,
                                    label,
                                    tint = c.text,
                                )
                            }
                        }
                    }
                }
                if (errorText != null) {
                    Spacer(Modifier.height(6.dp))
                    ErrorBanner(errorText)
                }
            }
        }
    }

    LaunchedEffect(hud) {
        if (hud == null || hud == "2.0x") return@LaunchedEffect
        delay(700)
        hud = null
    }
}

private fun formatPlayerTime(ms: Long): String {
    val total = (ms / 1000).coerceAtLeast(0)
    val h = total / 3600
    val m = (total % 3600) / 60
    val s = total % 60
    return if (h > 0) "%d:%02d:%02d".format(h, m, s) else "%02d:%02d".format(m, s)
}

private fun describePlaybackError(error: PlaybackException): String {
    val name = error.errorCodeName
    return when {
        error.errorCode == PlaybackException.ERROR_CODE_DECODER_INIT_FAILED ||
            error.errorCode == PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED ||
            error.errorCode == PlaybackException.ERROR_CODE_DECODING_FAILED ->
            "设备不支持该音视频编码（$name），请使用系统兼容的编码。"
        error.errorCode == PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS ->
            "节点返回 HTTP 错误，无法读取媒体流（$name）。"
        error.errorCode == PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED ||
            error.errorCode == PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT ->
            "无法连接节点读取媒体流（$name）。"
        else -> "播放失败：${error.message ?: name}"
    }
}
