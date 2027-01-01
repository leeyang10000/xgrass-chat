package com.xgrass.chat.ui

import android.app.Activity
import android.content.Context
import android.content.pm.ActivityInfo
import android.graphics.Color as AndroidColor
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.progressSemantics
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Replay
import androidx.compose.material.icons.outlined.AspectRatio
import androidx.compose.material.icons.outlined.ChatBubbleOutline
import androidx.compose.material.icons.outlined.CheckBox
import androidx.compose.material.icons.outlined.CheckBoxOutlineBlank
import androidx.compose.material.icons.outlined.ChevronLeft
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.ClosedCaption
import androidx.compose.material.icons.outlined.Fullscreen
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.LockOpen
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.MusicNote
import androidx.compose.material.icons.outlined.Repeat
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.SkipNext
import androidx.compose.material.icons.outlined.Speed
import androidx.compose.material.icons.outlined.SwapHoriz
import androidx.compose.material.icons.outlined.Lightbulb
import androidx.compose.material.icons.outlined.PlayCircleOutline
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material.icons.outlined.VolumeOff
import androidx.compose.material.icons.automirrored.outlined.VolumeUp
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupProperties
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.hls.HlsMediaSource
import androidx.media3.exoplayer.source.ProgressiveMediaSource
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.PlayerView
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.HlsPlaylist
import com.xgrass.chat.data.PreparedPreview
import com.xgrass.chat.data.PreviewSource
import com.xgrass.chat.domain.CueTrack
import com.xgrass.chat.domain.DanmakuItem
import com.xgrass.chat.domain.MediaCue
import com.xgrass.chat.domain.MediaCues
import com.xgrass.chat.domain.MediaDanmaku
import com.xgrass.chat.ui.components.ErrorBanner
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import android.os.SystemClock
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.roundToInt

private val PLAYBACK_RATES = listOf(0.5f, 0.75f, 1f, 1.25f, 1.5f, 2f)

private enum class VideoPanel { None, Captions, Speed, More }

private enum class PlayerDragKind { Undecided, Seek, Volume, Brightness, Pan }

private sealed class PlayerGestureHud {
    data class Seek(val currentMs: Long, val durationMs: Long, val deltaMs: Long) : PlayerGestureHud()
    data class Volume(val value: Float) : PlayerGestureHud()
    data class Brightness(val value: Float) : PlayerGestureHud()
}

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
    var showUnlock by remember(prepared) { mutableStateOf(false) }
    var speed by remember(prepared) { mutableFloatStateOf(1f) }
    var volume by remember(prepared) { mutableFloatStateOf(1f) }
    var speedMenu by remember { mutableStateOf(false) }
    var videoPanel by remember { mutableStateOf(VideoPanel.None) }
    val playerPrefs = remember { context.getSharedPreferences("xgrass.player", Context.MODE_PRIVATE) }
    var mirror by remember { mutableStateOf(playerPrefs.getBoolean("mirror", false)) }
    var loop by remember { mutableStateOf(playerPrefs.getBoolean("loop", false)) }
    var autoplay by remember { mutableStateOf(playerPrefs.getBoolean("autoplay", false)) }
    var ratio by remember { mutableStateOf(playerPrefs.getString("ratio", "auto") ?: "auto") }
    var hideBars by remember { mutableStateOf(playerPrefs.getBoolean("hideBars", false)) }
    var lightsOff by remember { mutableStateOf(playerPrefs.getBoolean("lightsOff", false)) }
    var captionLarge by remember { mutableStateOf(playerPrefs.getBoolean("captionLarge", false)) }
    fun persistChrome() {
        playerPrefs.edit()
            .putBoolean("mirror", mirror)
            .putBoolean("loop", loop)
            .putBoolean("autoplay", autoplay)
            .putString("ratio", ratio)
            .putBoolean("hideBars", hideBars)
            .putBoolean("lightsOff", lightsOff)
            .putBoolean("captionLarge", captionLarge)
            .apply()
    }
    var cueMenu by remember { mutableStateOf(false) }
    var coverExpanded by remember(prepared) { mutableStateOf(true) }
    var hud by remember { mutableStateOf<String?>(null) }
    var gestureHud by remember { mutableStateOf<PlayerGestureHud?>(null) }
    var videoZoom by remember(prepared) { mutableFloatStateOf(1f) }
    var videoPanX by remember(prepared) { mutableFloatStateOf(0f) }
    var videoPanY by remember(prepared) { mutableFloatStateOf(0f) }
    var gestureBusy by remember { mutableStateOf(false) }
    var skipNextTap by remember { mutableStateOf(false) }
    var scrubbing by remember { mutableStateOf(false) }
    var tracks by remember(prepared) { mutableStateOf<List<CueTrack>>(emptyList()) }
    var trackId by remember(prepared) { mutableStateOf("off") }
    var lastCaptionTrack by remember(prepared) { mutableStateOf("off") }
    val drawerScroll = rememberScrollState()
    var cues by remember(prepared) { mutableStateOf<List<MediaCue>>(emptyList()) }
    var danmakuOn by remember(prepared) { mutableStateOf(false) }
    var danmakuItems by remember(prepared) { mutableStateOf<List<DanmakuItem>>(emptyList()) }
    var tracksReady by remember(prepared) { mutableStateOf(false) }
    val captionTracks = remember(tracks) { MediaCues.captionTracks(tracks) }
    val danmakuTracks = remember(tracks) { MediaCues.danmakuTracks(tracks) }
    val scope = rememberCoroutineScope()
    val en = LocalAppLocale.current == "en"
    val reduceMotion = remember(context) {
        Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
    }
    val cuePath = (request.source as? PreviewSource.NodeFile)?.path
    val timeSec = position / 1000.0
    val lyrics = MediaCues.lyricsWindow(cues, timeSec)
    val staticLyrics = MediaCues.isStaticLyrics(cues)

    if (stream == null) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            ErrorBanner("无法获取媒体地址或节点连接已断开")
        }
        return
    }

    val player = remember(prepared) {
        ExoPlayer.Builder(context).build().apply {
            repeatMode = Player.REPEAT_MODE_OFF
            setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(C.USAGE_MEDIA)
                    .setContentType(
                        if (isVideo) C.AUDIO_CONTENT_TYPE_MOVIE else C.AUDIO_CONTENT_TYPE_MUSIC,
                    )
                    .build(),
                /* handleAudioFocus = */ true,
            )
            volume = 1f
        }
    }
    DisposableEffect(player) {
        onDispose {
            runCatching { player.pause() }
            val dying = player
            android.os.Handler(android.os.Looper.getMainLooper()).post {
                runCatching { dying.stop() }
                runCatching { dying.clearMediaItems() }
                runCatching { dying.release() }
            }
        }
    }
    LaunchedEffect(player, stream) {
        runCatching {
            val itemBuilder = MediaItem.Builder().setUri(stream.url)
            if (stream.hls) itemBuilder.setMimeType(MimeTypes.APPLICATION_M3U8)
            else if (stream.mime.isNotBlank()) itemBuilder.setMimeType(stream.mime)
            val mediaSource = if (stream.hls) {
                HlsMediaSource.Factory(stream.dataSourceFactory).createMediaSource(itemBuilder.build())
            } else {
                ProgressiveMediaSource.Factory(stream.dataSourceFactory).createMediaSource(itemBuilder.build())
            }
            player.setMediaSource(mediaSource)
            player.prepare()
            player.playWhenReady = autoplay
            player.volume = volume
            player.repeatMode = if (loop) Player.REPEAT_MODE_ONE else Player.REPEAT_MODE_OFF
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
                    duration = resolvedDurationMs(player, position)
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
            if (!scrubbing) {
                position = player.currentPosition.coerceAtLeast(0)
            }
            duration = resolvedDurationMs(player, position)
            delay(250)
        }
    }
    val danmakuSearch = rememberDanmakuSearch(
        path = cuePath,
        hasSidecar = danmakuTracks.isNotEmpty(),
        tracksReady = tracksReady,
        enabled = isVideo,
        repository = container.previewRepository,
        onSynced = {
            val target = cuePath
            if (target != null) {
                scope.launch {
                    val list = container.previewRepository.listCueTracks(target)
                    tracks = list
                    danmakuOn = MediaCues.defaultDanmakuTrack(list) != null
                }
            }
        },
    )
    LaunchedEffect(loop) {
        player.repeatMode = if (loop) Player.REPEAT_MODE_ONE else Player.REPEAT_MODE_OFF
    }
    LaunchedEffect(mirror, loop, autoplay, ratio, hideBars, lightsOff, captionLarge) {
        persistChrome()
    }
    LaunchedEffect(showControls, playing, locked, isVideo, cueMenu, speedMenu, videoPanel, danmakuSearch.open, gestureHud) {
        if (!isVideo || !showControls || !playing || locked || cueMenu || speedMenu || videoPanel != VideoPanel.None || danmakuSearch.open || gestureHud != null) {
            return@LaunchedEffect
        }
        delay(3_000)
        showControls = false
    }
    LaunchedEffect(cuePath) {
        videoPanel = VideoPanel.None
        lastCaptionTrack = "off"
        videoZoom = 1f
        videoPanX = 0f
        videoPanY = 0f
        gestureHud = null
        if (cuePath.isNullOrBlank()) {
            tracks = emptyList()
            trackId = "off"
            cues = emptyList()
            danmakuOn = false
            danmakuItems = emptyList()
            tracksReady = false
            return@LaunchedEffect
        }
        val list = container.previewRepository.listCueTracks(cuePath)
        tracks = list
        trackId = MediaCues.defaultCueTrack(list)?.id ?: "off"
        lastCaptionTrack = trackId
        danmakuOn = MediaCues.defaultDanmakuTrack(list) != null
        tracksReady = true
    }
    LaunchedEffect(cuePath, trackId) {
        if (cuePath.isNullOrBlank() || trackId == "off") {
            cues = emptyList()
            return@LaunchedEffect
        }
        cues = runCatching {
            MediaCues.parseCueSource(container.previewRepository.fetchCueFile(cuePath, trackId), trackId)
        }.getOrDefault(emptyList())
    }
    LaunchedEffect(cuePath, danmakuOn, danmakuTracks) {
        val id = MediaCues.defaultDanmakuTrack(danmakuTracks)?.id
        if (cuePath.isNullOrBlank() || !danmakuOn || id == null) {
            danmakuItems = emptyList()
            return@LaunchedEffect
        }
        danmakuItems = runCatching {
            MediaDanmaku.parseDanmakuSource(container.previewRepository.fetchCueFile(cuePath, id), id)
        }.getOrDefault(emptyList())
    }
    val restoreOrientation = remember { mutableIntStateOf(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED) }
    val lockedOrientation = remember { mutableStateOf(false) }
    DisposableEffect(fullscreen, isVideo) {
        val activity = context as? Activity
        if (activity != null && isVideo) {
            val window = activity.window
            val controller = WindowCompat.getInsetsController(window, window.decorView)
            if (fullscreen) {
                if (!lockedOrientation.value) {
                    restoreOrientation.intValue = activity.requestedOrientation
                    lockedOrientation.value = true
                }
                activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                controller.hide(WindowInsetsCompat.Type.systemBars())
                controller.systemBarsBehavior =
                    WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            } else {
                if (lockedOrientation.value) {
                    activity.requestedOrientation = restoreOrientation.intValue
                    lockedOrientation.value = false
                }
                controller.show(WindowInsetsCompat.Type.systemBars())
            }
        }
        onDispose {
            val restoreActivity = context as? Activity
            if (lockedOrientation.value) {
                restoreActivity?.requestedOrientation = restoreOrientation.intValue
                lockedOrientation.value = false
            }
            val restore = restoreActivity?.window
            if (restore != null) {
                WindowCompat.getInsetsController(restore, restore.decorView)
                    .show(WindowInsetsCompat.Type.systemBars())
            }
        }
    }

    fun leavePreview() {
        runCatching { player.pause() }
        onBack()
    }

    fun togglePlay() {
        if (ended) {
            player.seekTo(0)
            ended = false
        }
        if (player.isPlaying) player.pause() else player.play()
        showControls = true
    }

    fun toggleFullscreen() {
        setFullscreen(!fullscreen)
        showControls = true
    }

    fun seekToMs(next: Long) {
        val clamped = next.coerceIn(0L, max(0L, duration))
        player.seekTo(clamped)
        position = clamped
        ended = false
        showControls = true
    }

    fun seekBy(deltaMs: Long) {
        seekToMs(player.currentPosition + deltaMs)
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
    fun selectCaption(id: String) {
        trackId = id
        if (id != "off") lastCaptionTrack = id
    }
    fun toggleCaptions() {
        if (captionTracks.isEmpty()) return
        if (trackId == "off") {
            val target = captionTracks.firstOrNull { it.id == lastCaptionTrack } ?: captionTracks.first()
            selectCaption(target.id)
        } else {
            trackId = "off"
        }
    }
    fun closeVideoPanel() {
        videoPanel = VideoPanel.None
        showControls = true
    }
    fun resetVideoTransform() {
        videoZoom = 1f
        videoPanX = 0f
        videoPanY = 0f
    }
    val videoZoomed = videoZoom > 1.02f || abs(videoPanX) > 2f || abs(videoPanY) > 2f
    val latestPosition by rememberUpdatedState(position)
    val latestVolume by rememberUpdatedState(volume)
    val latestZoom by rememberUpdatedState(videoZoom)
    val latestPanX by rememberUpdatedState(videoPanX)
    val latestPanY by rememberUpdatedState(videoPanY)
    BackHandler(enabled = isVideo && videoPanel != VideoPanel.None) { closeVideoPanel() }

    BoxWithConstraints(Modifier.fillMaxSize()) {
        val landscapeLayout = maxWidth > maxHeight
        val portraitDrawer = isVideo && videoPanel == VideoPanel.More && !landscapeLayout
        val rootBg = if (isVideo && lightsOff) Color.Black else c.bg
        val safePadding = WindowInsets.safeDrawing.asPaddingValues()
        val safeLeft = safePadding.calculateLeftPadding(LocalLayoutDirection.current)
        val safeRight = safePadding.calculateRightPadding(LocalLayoutDirection.current)
        val statusTop = if (isVideo && !fullscreen) WindowInsets.statusBars.asPaddingValues().calculateTopPadding() else 0.dp
        val navBottom = if (isVideo && !fullscreen) WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() else 0.dp
        val contentHeight = (maxHeight - statusTop).coerceAtLeast(0.dp)
        val drawerMin = 180.dp
        val stageHeight = if (portraitDrawer) {
            minOf(maxWidth * 9f / 16f, (contentHeight - drawerMin).coerceAtLeast(120.dp))
        } else {
            contentHeight
        }
        val sidePanelOpen = isVideo && landscapeLayout && videoPanel != VideoPanel.None
        val showChrome = !isVideo || (!locked && !sidePanelOpen && (showControls || !playing || portraitDrawer))
        var retainedDrawerHeight by remember { mutableStateOf(0.dp) }
        val drawerHeight = if (portraitDrawer) (contentHeight - stageHeight).coerceAtLeast(0.dp) else retainedDrawerHeight
        LaunchedEffect(portraitDrawer, contentHeight, stageHeight) {
            if (portraitDrawer) retainedDrawerHeight = (contentHeight - stageHeight).coerceAtLeast(0.dp)
        }
        LaunchedEffect(landscapeLayout, videoPanel) {
            if (!landscapeLayout && (videoPanel == VideoPanel.Captions || videoPanel == VideoPanel.Speed)) {
                videoPanel = VideoPanel.None
            }
        }

        Box(Modifier.fillMaxSize().background(rootBg)) {
            if (!isVideo) {
                Column(Modifier.fillMaxSize().safeDrawingPadding()) {
                    MediaTopBar(
                        title = null,
                        en = en,
                        onBack = { leavePreview() },
                        onShare = onShare,
                    )
                    BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
                        val cover = minOf(220.dp, maxWidth * 0.56f, maxHeight * 0.42f).coerceAtLeast(88.dp)
                        Column(
                            Modifier.fillMaxSize().padding(horizontal = 20.dp),
                            horizontalAlignment = if (coverExpanded) Alignment.CenterHorizontally else Alignment.Start,
                            verticalArrangement = if (coverExpanded) Arrangement.Center else Arrangement.Top,
                        ) {
                            if (coverExpanded) {
                                AudioCover(
                                    expanded = true,
                                    size = cover,
                                    en = en,
                                    onToggle = { coverExpanded = false },
                                )
                                Spacer(Modifier.height(16.dp))
                                Text(
                                    prepared.displayName,
                                    color = c.text,
                                    fontWeight = FontWeight.SemiBold,
                                    fontSize = 16.sp,
                                    maxLines = 2,
                                    overflow = TextOverflow.Ellipsis,
                                    textAlign = TextAlign.Center,
                                )
                                AudioLyrics(
                                    cues = cues,
                                    lyrics = lyrics,
                                    staticLyrics = staticLyrics,
                                    reduceMotion = reduceMotion,
                                    onSeek = { seekToMs((it * 1000).toLong()) },
                                )
                            } else {
                                Row(
                                    Modifier.fillMaxWidth().padding(top = 12.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    AudioCover(
                                        expanded = false,
                                        size = 72.dp,
                                        en = en,
                                        onToggle = { coverExpanded = true },
                                    )
                                    Column(Modifier.weight(1f).padding(start = 14.dp)) {
                                        Text(
                                            prepared.displayName,
                                            color = c.text,
                                            fontWeight = FontWeight.SemiBold,
                                            fontSize = 16.sp,
                                            maxLines = 2,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                        if (lyrics.current.isNotBlank()) {
                                            Text(
                                                lyrics.current,
                                                color = c.tertiary,
                                                fontSize = 13.sp,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis,
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }
                    AudioDock(
                        position = position,
                        duration = duration,
                        playing = playing,
                        ended = ended,
                        volume = volume,
                        speed = speed,
                        speedMenu = speedMenu,
                        setSpeedMenu = { speedMenu = it },
                        cueMenu = cueMenu,
                        setCueMenu = { cueMenu = it },
                        tracks = captionTracks,
                        trackId = trackId,
                        onTrack = { trackId = it },
                        sliderColors = sliderColors,
                        en = en,
                        onSeek = { seekToMs(it) },
                        onTogglePlay = { togglePlay() },
                        onSeekBy = { seekBy(it) },
                        onVolume = {
                            volume = it
                            player.volume = it
                        },
                        onSpeed = { applySpeed(it) },
                        errorText = errorText,
                    )
                }
                if (buffering && errorText == null) {
                    CircularProgressIndicator(
                        modifier = Modifier.align(Alignment.Center).size(28.dp),
                        color = c.text,
                        strokeWidth = 2.dp,
                    )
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
            } else {
                Box(Modifier.fillMaxSize().padding(top = statusTop)) {
                    Box(
                        Modifier
                            .align(Alignment.TopStart)
                            .fillMaxWidth()
                            .height(stageHeight)
                            .clip(RectangleShape)
                            .then(if (sidePanelOpen) Modifier.clearAndSetSemantics {} else Modifier),
                    ) {
                        AndroidView(
                            modifier = Modifier
                                .fillMaxSize()
                                .graphicsLayer {
                                    val zoom = videoZoom
                                    scaleX = if (mirror) -zoom else zoom
                                    scaleY = zoom
                                    translationX = videoPanX
                                    translationY = videoPanY
                                },
                            factory = { ctx ->
                                PlayerView(ctx).apply {
                                    useController = false
                                    setShutterBackgroundColor(AndroidColor.BLACK)
                                    setBackgroundColor(AndroidColor.BLACK)
                                    this.player = player
                                }
                            },
                            update = { view ->
                                view.player = player
                                view.resizeMode = when {
                                    hideBars -> AspectRatioFrameLayout.RESIZE_MODE_ZOOM
                                    ratio != "auto" -> AspectRatioFrameLayout.RESIZE_MODE_FILL
                                    else -> AspectRatioFrameLayout.RESIZE_MODE_FIT
                                }
                                view.scaleX = 1f
                            },
                        )
                        DanmakuOverlay(
                            items = danmakuItems,
                            timeSec = timeSec,
                            playing = playing,
                            enabled = danmakuOn,
                            reduceMotion = reduceMotion,
                            modifier = Modifier.fillMaxSize(),
                        )
                        if (lyrics.current.isNotBlank()) {
                            val subtitleBottom = when {
                                !showChrome || locked -> 28.dp
                                landscapeLayout -> 96.dp + navBottom
                                else -> 52.dp
                            }
                            Text(
                                lyrics.current,
                                color = c.text,
                                fontWeight = FontWeight.SemiBold,
                                fontSize = if (captionLarge) 20.sp else 15.sp,
                                textAlign = TextAlign.Center,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier
                                    .align(Alignment.BottomCenter)
                                    .fillMaxWidth()
                                    .padding(horizontal = 16.dp)
                                    .padding(bottom = subtitleBottom)
                                    .background(c.bg.copy(alpha = 0.55f), RoundedCornerShape(8.dp))
                                    .padding(horizontal = 12.dp, vertical = 6.dp),
                            )
                        }
                        Box(
                            Modifier.fillMaxSize()
                                .pointerInput(locked, speed, videoPanel) {
                                    detectTapGestures(
                                        onTap = {
                                            if (skipNextTap) {
                                                skipNextTap = false
                                                return@detectTapGestures
                                            }
                                            when {
                                                videoPanel != VideoPanel.None -> if (!locked) closeVideoPanel()
                                                locked -> showUnlock = !showUnlock
                                                speedMenu || cueMenu -> {
                                                    speedMenu = false
                                                    cueMenu = false
                                                }
                                                else -> showControls = !showControls
                                            }
                                        },
                                        onDoubleTap = {
                                            if (locked) return@detectTapGestures
                                            if (videoPanel != VideoPanel.None) {
                                                closeVideoPanel()
                                                return@detectTapGestures
                                            }
                                            togglePlay()
                                        },
                                        onPress = {
                                            if (locked || videoPanel != VideoPanel.None) return@detectTapGestures
                                            var boosted = false
                                            coroutineScope {
                                                val booster = launch {
                                                    delay(450)
                                                    if (gestureBusy) return@launch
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
                                                        skipNextTap = true
                                                    }
                                                }
                                            }
                                        },
                                    )
                                }
                                .pointerInput(locked, videoPanel, duration) {
                                    if (locked || videoPanel != VideoPanel.None) return@pointerInput
                                    awaitEachGesture {
                                        val down = awaitFirstDown(requireUnconsumed = false)
                                        if (down.position.x < 48f) return@awaitEachGesture
                                        var kind = PlayerDragKind.Undecided
                                        var pinching = false
                                        var seekAnchor = latestPosition
                                        var volumeAnchor = latestVolume
                                        var brightnessAnchor = 0.5f
                                        var pinchBase = latestZoom
                                        var pinchSpan = 1f
                                        var panAnchorX = latestPanX
                                        var panAnchorY = latestPanY
                                        var lastLiveSeek = -1L
                                        var lastLiveAt = 0L
                                        try {
                                            while (true) {
                                                val event = awaitPointerEvent()
                                                val fingers = event.changes.filter { it.pressed }
                                                if (fingers.isEmpty()) break
                                                if (fingers.size >= 2) {
                                                    val dist = (fingers[0].position - fingers[1].position).getDistance()
                                                    if (!pinching) {
                                                        pinching = true
                                                        kind = PlayerDragKind.Undecided
                                                        gestureHud = null
                                                        scrubbing = false
                                                        pinchBase = latestZoom
                                                        pinchSpan = dist.coerceAtLeast(1f)
                                                        panAnchorX = latestPanX
                                                        panAnchorY = latestPanY
                                                        gestureBusy = true
                                                        skipNextTap = true
                                                    }
                                                    val scale = (pinchBase * (dist / pinchSpan)).coerceIn(1f, 4f)
                                                    videoZoom = scale
                                                    val maxX = max(0f, size.width * (scale - 1f) / 2f)
                                                    val maxY = max(0f, size.height * (scale - 1f) / 2f)
                                                    videoPanX = panAnchorX.coerceIn(-maxX, maxX)
                                                    videoPanY = panAnchorY.coerceIn(-maxY, maxY)
                                                    event.changes.forEach { it.consume() }
                                                    continue
                                                }
                                                if (pinching) {
                                                    pinching = false
                                                    if (videoZoom <= 1.02f) {
                                                        resetVideoTransform()
                                                    }
                                                    panAnchorX = videoPanX
                                                    panAnchorY = videoPanY
                                                }
                                                val travel = fingers[0].position - down.position
                                                if (kind == PlayerDragKind.Undecided) {
                                                    if (travel.getDistance() < viewConfiguration.touchSlop) continue
                                                    val zoomed = latestZoom > 1.02f || abs(latestPanX) > 2f || abs(latestPanY) > 2f
                                                    kind = when {
                                                        zoomed -> PlayerDragKind.Pan
                                                        abs(travel.x) >= abs(travel.y) -> PlayerDragKind.Seek
                                                        down.position.x < size.width * 0.5f -> PlayerDragKind.Brightness
                                                        else -> PlayerDragKind.Volume
                                                    }
                                                    gestureBusy = true
                                                    skipNextTap = true
                                                    when (kind) {
                                                        PlayerDragKind.Seek -> {
                                                            seekAnchor = latestPosition
                                                            scrubbing = true
                                                            showControls = true
                                                        }
                                                        PlayerDragKind.Volume -> volumeAnchor = latestVolume
                                                        PlayerDragKind.Brightness -> {
                                                            val attrs = (context as? Activity)?.window?.attributes
                                                            brightnessAnchor = if (attrs == null || attrs.screenBrightness < 0f) {
                                                                0.5f
                                                            } else {
                                                                attrs.screenBrightness
                                                            }
                                                        }
                                                        PlayerDragKind.Pan -> {
                                                            panAnchorX = latestPanX
                                                            panAnchorY = latestPanY
                                                        }
                                                        PlayerDragKind.Undecided -> Unit
                                                    }
                                                }
                                                val reach = max(size.height * 0.7f, 1f)
                                                when (kind) {
                                                    PlayerDragKind.Seek -> {
                                                        val span = minOf(max(duration, 15_000L), 180_000L).toFloat()
                                                        val delta = (travel.x / size.width.coerceAtLeast(1f)) * span
                                                        val next = (seekAnchor + delta.toLong()).coerceIn(0L, max(0L, duration))
                                                        position = next
                                                        gestureHud = PlayerGestureHud.Seek(next, duration, delta.toLong())
                                                        val now = SystemClock.uptimeMillis()
                                                        if (abs(next - lastLiveSeek) >= 120L && now - lastLiveAt >= 40L) {
                                                            lastLiveSeek = next
                                                            lastLiveAt = now
                                                            player.seekTo(next)
                                                        }
                                                        fingers[0].consume()
                                                    }
                                                    PlayerDragKind.Brightness -> {
                                                        val next = (brightnessAnchor + (-travel.y / reach)).coerceIn(0.05f, 1f)
                                                        (context as? Activity)?.window?.let { window ->
                                                            window.attributes = window.attributes.apply { screenBrightness = next }
                                                        }
                                                        gestureHud = PlayerGestureHud.Brightness(next)
                                                        fingers[0].consume()
                                                    }
                                                    PlayerDragKind.Volume -> {
                                                        val next = (volumeAnchor + (-travel.y / reach)).coerceIn(0f, 1f)
                                                        player.volume = next
                                                        volume = next
                                                        gestureHud = PlayerGestureHud.Volume(next)
                                                        fingers[0].consume()
                                                    }
                                                    PlayerDragKind.Pan -> {
                                                        val zoom = latestZoom.coerceAtLeast(1f)
                                                        val maxX = max(0f, size.width * (zoom - 1f) / 2f)
                                                        val maxY = max(0f, size.height * (zoom - 1f) / 2f)
                                                        videoPanX = (panAnchorX + travel.x).coerceIn(-maxX, maxX)
                                                        videoPanY = (panAnchorY + travel.y).coerceIn(-maxY, maxY)
                                                        fingers[0].consume()
                                                    }
                                                    PlayerDragKind.Undecided -> Unit
                                                }
                                            }
                                        } finally {
                                            if (kind == PlayerDragKind.Seek) {
                                                player.seekTo(position)
                                                ended = false
                                                scrubbing = false
                                            }
                                            if (videoZoom <= 1.02f) resetVideoTransform()
                                            gestureHud = null
                                            gestureBusy = false
                                        }
                                    }
                                },
                        ) {}
                        if (buffering && errorText == null) {
                            CircularProgressIndicator(
                                modifier = Modifier.align(Alignment.Center).size(28.dp),
                                color = c.text,
                                strokeWidth = 2.dp,
                            )
                        }
                        if (gestureHud != null) {
                            PlayerGestureHudCard(
                                item = gestureHud!!,
                                blue = c.blue,
                                modifier = Modifier.align(Alignment.Center),
                            )
                        } else if (hud != null) {
                            Text(
                                hud!!,
                                color = c.text,
                                modifier = Modifier.align(Alignment.Center)
                                    .background(c.surface.copy(alpha = 0.86f), RoundedCornerShape(10.dp))
                                    .padding(horizontal = 14.dp, vertical = 8.dp),
                            )
                        }
                        if (showChrome && !locked) {
                            MediaTopBar(
                                title = prepared.displayName,
                                en = en,
                                onBack = { if (fullscreen) setFullscreen(false) else leavePreview() },
                                onShare = null,
                                onMore = {
                                    showControls = true
                                    videoPanel = if (videoPanel == VideoPanel.More) VideoPanel.None else VideoPanel.More
                                },
                                isVideo = true,
                                modifier = Modifier
                                    .align(Alignment.TopStart)
                                    .padding(start = safeLeft, end = safeRight),
                            )
                            VideoDock(
                                position = position,
                                duration = duration,
                                playing = playing,
                                ended = ended,
                                landscape = landscapeLayout,
                                speed = speed,
                                speedOpen = videoPanel == VideoPanel.Speed,
                                onSpeedButton = {
                                    showControls = true
                                    videoPanel = if (videoPanel == VideoPanel.Speed) VideoPanel.None else VideoPanel.Speed
                                },
                                captionsOpen = videoPanel == VideoPanel.Captions,
                                captionsActive = trackId != "off",
                                hasCaptions = captionTracks.isNotEmpty(),
                                onCaptions = {
                                    showControls = true
                                    videoPanel = if (videoPanel == VideoPanel.Captions) VideoPanel.None else VideoPanel.Captions
                                },
                                danmakuOn = danmakuOn,
                                hasDanmaku = danmakuTracks.isNotEmpty(),
                                onDanmaku = { danmakuOn = it },
                                canSearch = cuePath != null,
                                searchOpen = danmakuSearch.open,
                                onSearch = {
                                    showControls = true
                                    danmakuSearch.openSearch()
                                },
                                sliderColors = sliderColors,
                                en = en,
                                navBottom = navBottom,
                                compactBottom = portraitDrawer,
                                onSeek = { seekToMs(it) },
                                onTogglePlay = { togglePlay() },
                                onFullscreen = { toggleFullscreen() },
                                errorText = errorText,
                                modifier = Modifier
                                    .align(Alignment.BottomCenter)
                                    .padding(start = safeLeft, end = safeRight),
                            )
                        }
                        if (videoZoomed) {
                            val resetBottom = when {
                                !showChrome || locked -> 36.dp
                                landscapeLayout -> 96.dp + navBottom
                                portraitDrawer -> 60.dp
                                else -> 52.dp + navBottom
                            }
                            Box(
                                Modifier
                                    .align(Alignment.BottomCenter)
                                    .padding(bottom = resetBottom)
                                    .heightIn(min = 44.dp)
                                    .clickable(role = Role.Button) { resetVideoTransform() }
                                    .semantics {
                                        contentDescription = if (en) "Reset video size" else "还原画面"
                                    },
                                contentAlignment = Alignment.Center,
                            ) {
                                Text(
                                    if (en) "Reset" else "还原画面",
                                    color = Color.White,
                                    fontSize = 13.sp,
                                    fontWeight = FontWeight.SemiBold,
                                    modifier = Modifier
                                        .background(Color.Black.copy(alpha = 0.58f), RoundedCornerShape(50))
                                        .padding(horizontal = 16.dp, vertical = 8.dp),
                                )
                            }
                        }
                        if (fullscreen && videoPanel == VideoPanel.None &&
                            ((!locked && (showControls || !playing)) || (locked && showUnlock))
                        ) {
                            PlayerLockButton(
                                locked = locked,
                                en = en,
                                onClick = {
                                    if (locked) {
                                        locked = false
                                        showUnlock = false
                                        showControls = true
                                    } else {
                                        locked = true
                                        showUnlock = false
                                        showControls = false
                                        speedMenu = false
                                        cueMenu = false
                                        videoPanel = VideoPanel.None
                                    }
                                },
                                modifier = Modifier
                                    .align(Alignment.CenterStart)
                                    .safeDrawingPadding()
                                    .padding(start = 12.dp),
                            )
                            if (locked && showUnlock) {
                                PlayerLockButton(
                                    locked = true,
                                    en = en,
                                    onClick = {
                                        locked = false
                                        showUnlock = false
                                        showControls = true
                                    },
                                    modifier = Modifier
                                        .align(Alignment.CenterEnd)
                                        .safeDrawingPadding()
                                        .padding(end = 12.dp),
                                )
                            }
                        }
                    }
                    AnimatedVisibility(
                        visible = portraitDrawer,
                        enter = if (reduceMotion) {
                            fadeIn(tween(150))
                        } else {
                            slideInVertically(tween(180)) { it } + fadeIn(tween(150))
                        },
                        exit = if (reduceMotion) {
                            fadeOut(tween(150))
                        } else {
                            slideOutVertically(tween(180)) { it } + fadeOut(tween(150))
                        },
                        modifier = Modifier.align(Alignment.BottomCenter),
                    ) {
                        PlayerDrawer(
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(drawerHeight),
                            scrollState = drawerScroll,
                            en = en,
                            safeBottom = navBottom,
                            onShare = {
                                closeVideoPanel()
                                onShare()
                            },
                            canSearch = cuePath != null,
                            onSearch = {
                                closeVideoPanel()
                                danmakuSearch.openSearch()
                            },
                            speed = speed,
                            onSpeed = { applySpeed(it) },
                            autoplay = autoplay,
                            onAutoplay = { autoplay = it },
                            loop = loop,
                            onLoop = { loop = it },
                            hasCaptions = captionTracks.isNotEmpty(),
                            captionsOn = trackId != "off",
                            onToggleCaptions = { toggleCaptions() },
                            mirror = mirror,
                            onMirror = { mirror = it },
                            ratio = ratio,
                            onRatio = { ratio = it },
                            hideBars = hideBars,
                            onHideBars = { hideBars = it },
                            lightsOff = lightsOff,
                            onLightsOff = { lightsOff = it },
                            onDismiss = { closeVideoPanel() },
                        )
                    }
                    if (landscapeLayout) {
                        AnimatedContent(
                            targetState = videoPanel,
                            transitionSpec = {
                                val dur = 180
                                if (reduceMotion) {
                                    fadeIn(tween(150)) togetherWith fadeOut(tween(150))
                                } else if (targetState != VideoPanel.None) {
                                    (slideInHorizontally(tween(dur)) { it } + fadeIn(tween(dur))) togetherWith
                                        fadeOut(tween(dur))
                                } else {
                                    (slideOutHorizontally(tween(dur)) { it } + fadeOut(tween(dur))) togetherWith
                                        fadeIn(tween(dur))
                                }
                            },
                            modifier = Modifier.fillMaxSize(),
                            label = "videoPanel",
                        ) { target ->
                            if (target == VideoPanel.None) {
                                Box(Modifier.fillMaxSize())
                            } else {
                                LandscapePanelOverlay(
                                    target = target,
                                    maxWidth = maxWidth,
                                    contentHeight = contentHeight,
                                    safeRight = safeRight,
                                    navBottom = navBottom,
                                    onDismiss = { closeVideoPanel() },
                                    en = en,
                                    tracks = captionTracks,
                                    trackId = trackId,
                                    onTrack = { selectCaption(it) },
                                    captionLarge = captionLarge,
                                    onCaptionLarge = { captionLarge = !captionLarge },
                                    speed = speed,
                                    onSpeed = {
                                        applySpeed(it)
                                        closeVideoPanel()
                                    },
                                    canShare = true,
                                    onShare = {
                                        closeVideoPanel()
                                        onShare()
                                    },
                                    canSearch = cuePath != null,
                                    onSearch = {
                                        closeVideoPanel()
                                        danmakuSearch.openSearch()
                                    },
                                    autoplay = autoplay,
                                    onAutoplay = { autoplay = it },
                                    loop = loop,
                                    onLoop = { loop = it },
                                    mirror = mirror,
                                    onMirror = { mirror = it },
                                    ratio = ratio,
                                    onRatio = { ratio = it },
                                    hideBars = hideBars,
                                    onHideBars = { hideBars = it },
                                    lightsOff = lightsOff,
                                    onLightsOff = { lightsOff = it },
                                    reduceMotion = reduceMotion,
                                )
                            }
                        }
                    }
                }
            }
            DanmakuSearchDialog(state = danmakuSearch, en = en)
        }
    }

    LaunchedEffect(locked, showUnlock) {
        if (!locked || !showUnlock) return@LaunchedEffect
        delay(3000)
        if (locked) showUnlock = false
    }

    LaunchedEffect(hud) {
        if (hud == null || hud == "2.0x") return@LaunchedEffect
        delay(700)
        hud = null
    }
}

@Composable
private fun MediaTopBar(
    title: String?,
    en: Boolean,
    onBack: () -> Unit,
    onShare: (() -> Unit)? = null,
    onMore: (() -> Unit)? = null,
    isVideo: Boolean = false,
    modifier: Modifier = Modifier,
) {
    val c = LocalXColors.current
    val tint = if (isVideo) Color.White else c.text
    Row(
        modifier
            .fillMaxWidth()
            .then(if (isVideo) Modifier else Modifier.safeDrawingPadding())
            .background(
                Brush.verticalGradient(
                    listOf(
                        if (isVideo) Color.Black.copy(alpha = 0.55f) else c.bg.copy(alpha = 0.72f),
                        Color.Transparent,
                    ),
                ),
            )
            .padding(horizontal = 4.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(onClick = onBack, modifier = Modifier.size(48.dp)) {
            Icon(Icons.Outlined.ChevronLeft, if (en) "Back" else "返回", tint = tint)
        }
        Text(
            title.orEmpty(),
            color = tint,
            fontWeight = FontWeight.SemiBold,
            fontSize = 14.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        if (onShare != null) {
            IconButton(onClick = onShare, modifier = Modifier.size(48.dp)) {
                Icon(Icons.Outlined.Share, if (en) "Share" else "分享", tint = tint)
            }
        }
        if (onMore != null) {
            IconButton(onClick = onMore, modifier = Modifier.size(48.dp)) {
                Icon(Icons.Outlined.MoreVert, if (en) "More" else "更多", tint = tint)
            }
        }
    }
}

@Composable
private fun AudioCover(
    expanded: Boolean,
    size: androidx.compose.ui.unit.Dp,
    en: Boolean,
    onToggle: () -> Unit,
) {
    val c = LocalXColors.current
    Box(
        Modifier
            .size(size)
            .clip(RoundedCornerShape(if (expanded) 20.dp else 12.dp))
            .background(c.blueSoft)
            .clickable(
                onClickLabel = if (expanded) (if (en) "Collapse cover" else "收起封面") else (if (en) "Enlarge cover" else "展开封面"),
            ) { onToggle() },
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            Icons.Outlined.MusicNote,
            null,
            tint = c.blue,
            modifier = Modifier.size(if (expanded) 64.dp else 28.dp),
        )
    }
}

@Composable
private fun AudioLyrics(
    cues: List<MediaCue>,
    lyrics: com.xgrass.chat.domain.LyricsWindow,
    staticLyrics: Boolean,
    reduceMotion: Boolean,
    onSeek: (Double) -> Unit,
) {
    val c = LocalXColors.current
    if (cues.isEmpty()) return
    if (staticLyrics) {
        Text(
            cues[0].text,
            color = c.text,
            fontSize = 14.sp,
            textAlign = TextAlign.Center,
            modifier = Modifier
                .padding(top = 16.dp)
                .height(96.dp)
                .verticalScroll(rememberScrollState()),
        )
        return
    }
    val visible = listOfNotNull(
        lyrics.previous.takeIf { it.isNotEmpty() }?.let { it to false },
        lyrics.current.takeIf { lyrics.index >= 0 }?.let { it to true },
        lyrics.next.takeIf { it.isNotEmpty() }?.let { it to false },
    )
    if (visible.isEmpty() && cues.isNotEmpty()) {
        Text(
            cues.first().text,
            color = c.tertiary,
            fontSize = 13.sp,
            modifier = Modifier.padding(top = 16.dp),
        )
        return
    }
    Column(
        Modifier.padding(top = 16.dp).height(if (reduceMotion) androidx.compose.ui.unit.Dp.Unspecified else 76.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        val rows = if (reduceMotion) {
            listOfNotNull(lyrics.current.takeIf { it.isNotEmpty() }?.let { it to true })
        } else {
            visible
        }
        rows.forEachIndexed { _, (text, current) ->
            val cue = cues.getOrNull(
                if (current) lyrics.index else if (text == lyrics.previous) lyrics.index - 1 else lyrics.index + 1,
            )
            Text(
                text,
                color = if (current) c.text else c.tertiary,
                fontWeight = if (current) FontWeight.SemiBold else FontWeight.Normal,
                fontSize = 14.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                textAlign = TextAlign.Center,
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable(enabled = cue != null) { cue?.let { onSeek(it.start) } }
                    .padding(vertical = 4.dp),
            )
        }
    }
}

@Composable
private fun AudioDock(
    position: Long,
    duration: Long,
    playing: Boolean,
    ended: Boolean,
    volume: Float,
    speed: Float,
    speedMenu: Boolean,
    setSpeedMenu: (Boolean) -> Unit,
    cueMenu: Boolean,
    setCueMenu: (Boolean) -> Unit,
    tracks: List<CueTrack>,
    trackId: String,
    onTrack: (String) -> Unit,
    sliderColors: androidx.compose.material3.SliderColors,
    en: Boolean,
    onSeek: (Long) -> Unit,
    onTogglePlay: () -> Unit,
    onSeekBy: (Long) -> Unit,
    onVolume: (Float) -> Unit,
    onSpeed: (Float) -> Unit,
    errorText: String?,
) {
    val c = LocalXColors.current
    Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp)) {
        PlayerTimeline(position, duration, sliderColors, onSeek, muted = true)
        Row(
            Modifier.fillMaxWidth().padding(top = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.Center,
        ) {
            SkipButton(-15, en)
            { onSeekBy(-15_000L) }
            IconButton(
                onClick = onTogglePlay,
                modifier = Modifier
                    .padding(horizontal = 12.dp)
                    .size(56.dp)
                    .background(c.primary, CircleShape),
            ) {
                Icon(
                    if (playing) Icons.Filled.Pause else if (ended) Icons.Filled.Replay else Icons.Filled.PlayArrow,
                    if (playing) (if (en) "Pause" else "暂停") else if (ended) (if (en) "Replay" else "重播") else (if (en) "Play" else "播放"),
                    tint = c.primaryForeground,
                )
            }
            SkipButton(15, en)
            { onSeekBy(15_000L) }
        }
        Row(
            Modifier.fillMaxWidth().padding(top = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(Icons.AutoMirrored.Outlined.VolumeUp, if (en) "Volume" else "音量", tint = c.tertiary, modifier = Modifier.size(18.dp))
            Slider(
                value = volume,
                onValueChange = onVolume,
                modifier = Modifier.weight(1f).padding(horizontal = 8.dp),
                colors = sliderColors,
            )
            SpeedMenu(speed, speedMenu, setSpeedMenu, en, onSpeed)
            CueMenu(kindLyrics = true, tracks, trackId, cueMenu, setCueMenu, onTrack, en)
        }
        if (errorText != null) {
            Spacer(Modifier.height(6.dp))
            ErrorBanner(errorText)
        }
    }
}

@Composable
private fun VideoDock(
    position: Long,
    duration: Long,
    playing: Boolean,
    ended: Boolean,
    landscape: Boolean,
    speed: Float,
    speedOpen: Boolean,
    onSpeedButton: () -> Unit,
    captionsOpen: Boolean,
    captionsActive: Boolean,
    hasCaptions: Boolean,
    onCaptions: () -> Unit,
    danmakuOn: Boolean,
    hasDanmaku: Boolean,
    onDanmaku: (Boolean) -> Unit,
    canSearch: Boolean,
    searchOpen: Boolean,
    onSearch: () -> Unit,
    sliderColors: androidx.compose.material3.SliderColors,
    en: Boolean,
    navBottom: Dp,
    compactBottom: Boolean = false,
    onSeek: (Long) -> Unit,
    onTogglePlay: () -> Unit,
    onFullscreen: () -> Unit,
    errorText: String?,
    modifier: Modifier = Modifier,
) {
    val c = LocalXColors.current
    val onVideo = Color.White
    val videoSlider = SliderDefaults.colors(
        thumbColor = c.blue,
        activeTrackColor = c.blue,
        inactiveTrackColor = onVideo.copy(alpha = 0.32f),
    )
    val fontScale = LocalDensity.current.fontScale
    Column(
        modifier
            .fillMaxWidth()
            .background(
                Brush.verticalGradient(
                    listOf(Color.Transparent, Color.Black.copy(alpha = 0.78f)),
                ),
            )
            .padding(
                start = if (landscape) 12.dp else 8.dp,
                end = if (landscape) 12.dp else 8.dp,
                top = 4.dp,
                bottom = when {
                    landscape -> 8.dp + navBottom
                    compactBottom -> 4.dp
                    else -> maxOf(4.dp, navBottom + 4.dp)
                },
            ),
    ) {
        if (landscape) {
            PlayerTimeline(
                position,
                duration,
                videoSlider,
                onSeek,
                muted = false,
                showTimes = true,
                onVideo = true,
            )
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(onClick = onTogglePlay, modifier = Modifier.size(48.dp)) {
                    Icon(
                        if (playing) Icons.Filled.Pause else if (ended) Icons.Filled.Replay else Icons.Filled.PlayArrow,
                        if (playing) (if (en) "Pause" else "暂停") else if (ended) (if (en) "Replay" else "重播") else (if (en) "Play" else "播放"),
                        tint = onVideo,
                        modifier = Modifier.size(18.dp),
                    )
                }
                IconButton(
                    onClick = { onDanmaku(!danmakuOn) },
                    enabled = hasDanmaku,
                    modifier = Modifier.size(48.dp).semantics {
                        contentDescription = if (danmakuOn) {
                            if (en) "Hide danmaku" else "关闭弹幕"
                        } else {
                            if (en) "Show danmaku" else "开启弹幕"
                        }
                        toggleableState = if (hasDanmaku && danmakuOn) ToggleableState.On else ToggleableState.Off
                    },
                ) {
                    DanmakuToggleIcon(
                        on = hasDanmaku && danmakuOn,
                        tint = if (hasDanmaku && danmakuOn) c.blue else onVideo.copy(alpha = if (hasDanmaku) 1f else 0.45f),
                    )
                }
                if (canSearch) {
                    IconButton(
                        onClick = onSearch,
                        modifier = Modifier.size(48.dp).semantics {
                            contentDescription = if (en) "Search danmaku" else "搜索弹幕"
                        },
                    ) {
                        Icon(
                            Icons.Outlined.Search,
                            contentDescription = null,
                            tint = if (searchOpen) c.blue else onVideo,
                        )
                    }
                }
                Spacer(Modifier.weight(1f))
                if (hasCaptions) {
                    TextButton(
                        onClick = onCaptions,
                        modifier = Modifier.height(48.dp).semantics {
                            contentDescription = if (en) "Captions" else "字幕"
                            selected = captionsActive
                        },
                    ) {
                        Text(
                            if (en) "Captions" else "字幕",
                            color = if (captionsOpen || captionsActive) c.blue else onVideo,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 13.sp,
                        )
                    }
                }
                TextButton(
                    onClick = onSpeedButton,
                    modifier = Modifier.height(48.dp).semantics {
                        contentDescription = if (en) "Speed" else "倍速"
                        selected = speedOpen
                    },
                ) {
                    Text(
                        if (speed == 1f) (if (en) "Speed" else "倍速") else speedLabel(speed),
                        color = if (speedOpen) c.blue else onVideo,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 13.sp,
                    )
                }
            }
        } else {
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(onClick = onTogglePlay, modifier = Modifier.size(48.dp)) {
                    Icon(
                        if (playing) Icons.Filled.Pause else if (ended) Icons.Filled.Replay else Icons.Filled.PlayArrow,
                        if (playing) (if (en) "Pause" else "暂停") else if (ended) (if (en) "Replay" else "重播") else (if (en) "Play" else "播放"),
                        tint = onVideo,
                        modifier = Modifier.size(18.dp),
                    )
                }
                IconButton(
                    onClick = { onDanmaku(!danmakuOn) },
                    enabled = hasDanmaku,
                    modifier = Modifier.size(48.dp).semantics {
                        contentDescription = if (danmakuOn) {
                            if (en) "Hide danmaku" else "关闭弹幕"
                        } else {
                            if (en) "Show danmaku" else "开启弹幕"
                        }
                        toggleableState = if (hasDanmaku && danmakuOn) ToggleableState.On else ToggleableState.Off
                    },
                ) {
                    DanmakuToggleIcon(
                        on = hasDanmaku && danmakuOn,
                        tint = if (hasDanmaku && danmakuOn) c.blue else onVideo.copy(alpha = if (hasDanmaku) 1f else 0.45f),
                    )
                }
                PlayerSeekBar(
                    position = position,
                    duration = duration,
                    accent = c.blue,
                    track = onVideo.copy(alpha = 0.32f),
                    enabled = duration > 0,
                    onSeek = onSeek,
                    contentDescription = if (en) "Seek" else "进度",
                    modifier = Modifier.weight(1f).padding(horizontal = 4.dp),
                )
                val fullTime = "${formatPlayerTime(position)}/${formatPlayerTime(duration)}"
                val displayTime = if (fontScale > 1.25f || fullTime.length > 11) formatPlayerTime(position) else fullTime
                Text(
                    displayTime,
                    color = onVideo,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                    modifier = Modifier
                        .padding(horizontal = 4.dp)
                        .semantics {
                            contentDescription = if (en) "Time $fullTime" else "时间 $fullTime"
                        },
                )
                IconButton(onClick = onFullscreen, modifier = Modifier.size(48.dp)) {
                    Icon(
                        Icons.Outlined.Fullscreen,
                        if (en) "Full screen" else "全屏",
                        tint = onVideo,
                    )
                }
            }
        }
        if (errorText != null) {
            Spacer(Modifier.height(6.dp))
            ErrorBanner(errorText)
        }
    }
}

@Composable
private fun SkipButton(seconds: Int, en: Boolean, onClick: () -> Unit) {
    val c = LocalXColors.current
    val label = if (seconds < 0) {
        if (en) "Skip back ${-seconds} seconds" else "快退 ${-seconds} 秒"
    } else {
        if (en) "Skip forward $seconds seconds" else "快进 $seconds 秒"
    }
    TextButton(
        onClick = onClick,
        modifier = Modifier.size(48.dp).semantics { contentDescription = label },
    ) {
        Text("${if (seconds > 0) "+" else ""}$seconds", color = c.text, fontWeight = FontWeight.SemiBold)
    }
}

@Composable
private fun SpeedMenu(
    speed: Float,
    open: Boolean,
    setOpen: (Boolean) -> Unit,
    en: Boolean,
    onSpeed: (Float) -> Unit,
) {
    val c = LocalXColors.current
    Box {
        TextButton(onClick = { setOpen(!open) }, modifier = Modifier.height(40.dp)) {
            Text(
                if (speed == 1f) (if (en) "Speed" else "倍速") else speedLabel(speed),
                color = c.blue,
                fontWeight = FontWeight.SemiBold,
                fontSize = 13.sp,
            )
        }
        if (open) {
            val density = LocalDensity.current
            Popup(
                alignment = Alignment.BottomCenter,
                offset = IntOffset(0, with(density) { (-48).dp.roundToPx() }),
                onDismissRequest = { setOpen(false) },
                properties = PopupProperties(focusable = true),
            ) {
                PlayerSpeedColumn(speed, en, onSpeed)
            }
        }
    }
}

@Composable
private fun PlayerLockButton(
    locked: Boolean,
    en: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    IconButton(
        onClick = onClick,
        modifier = modifier
            .size(48.dp)
            .background(Color.Black.copy(alpha = 0.45f), CircleShape),
    ) {
        Icon(
            if (locked) Icons.Outlined.LockOpen else Icons.Outlined.Lock,
            if (locked) (if (en) "Unlock" else "解锁") else (if (en) "Lock" else "锁定"),
            tint = Color.White,
        )
    }
}

private data class SidePanelMetrics(val width: Dp, val trailing: Dp)

private fun sidePanelMetrics(kind: VideoPanel, width: Dp, safeTrailing: Dp): SidePanelMetrics {
    val w = when (kind) {
        VideoPanel.Captions -> (width * 0.24f).coerceIn(208.dp, 280.dp)
        VideoPanel.More -> (width * 0.37f).coerceIn(296.dp, 400.dp)
        VideoPanel.Speed -> 128.dp
        VideoPanel.None -> 0.dp
    }
    val trailing = when (kind) {
        VideoPanel.Captions -> maxOf(width * 0.04f, safeTrailing + 8.dp)
        VideoPanel.More -> maxOf(width * 0.09f, safeTrailing + 8.dp)
        VideoPanel.Speed -> maxOf(16.dp, safeTrailing + 8.dp)
        VideoPanel.None -> 0.dp
    }
    val fitted = minOf(w, maxOf(160.dp, width - trailing - 16.dp))
    return SidePanelMetrics(fitted, trailing)
}

private fun rateText(rate: Float): String {
    val raw = if (rate % 1f == 0f) "${rate.toInt()}" else "$rate"
    return if (rate % 1f == 0f) "$raw.0" else raw
}

private fun captionDisplayLabel(tracks: List<CueTrack>, track: CueTrack, en: Boolean): String {
    val duplicate = tracks.count { it.label == track.label } > 1
    if (!duplicate) return track.label
    val lang = track.lang?.trim().orEmpty()
    if (lang.isNotEmpty()) return "${track.label} · $lang"
    val source = if (track.kind == "sidecar") (if (en) "Sidecar" else "侧车") else (if (en) "Embedded" else "内嵌")
    return "${track.label} · $source"
}

private fun captionFullLabel(track: CueTrack, en: Boolean): String {
    val lang = track.lang?.trim().orEmpty()
    val source = if (track.kind == "sidecar") (if (en) "Sidecar" else "侧车") else (if (en) "Embedded" else "内嵌")
    return listOf(track.label, lang, source).filter { it.isNotEmpty() }.joinToString(" · ")
}

@Composable
private fun panelSwitchColors(c: XColors, dark: Boolean) = SwitchDefaults.colors(
    checkedTrackColor = c.blue,
    checkedThumbColor = Color.White,
    checkedBorderColor = Color.Transparent,
    uncheckedTrackColor = if (dark) Color.White.copy(alpha = 0.28f) else c.border,
    uncheckedThumbColor = if (dark) Color.White else c.caption,
    uncheckedBorderColor = Color.Transparent,
)

@Composable
private fun LandscapePanelOverlay(
    target: VideoPanel,
    maxWidth: Dp,
    contentHeight: Dp,
    safeRight: Dp,
    navBottom: Dp,
    onDismiss: () -> Unit,
    en: Boolean,
    tracks: List<CueTrack>,
    trackId: String,
    onTrack: (String) -> Unit,
    captionLarge: Boolean,
    onCaptionLarge: () -> Unit,
    speed: Float,
    onSpeed: (Float) -> Unit,
    canShare: Boolean,
    onShare: () -> Unit,
    canSearch: Boolean,
    onSearch: () -> Unit,
    autoplay: Boolean,
    onAutoplay: (Boolean) -> Unit,
    loop: Boolean,
    onLoop: (Boolean) -> Unit,
    mirror: Boolean,
    onMirror: (Boolean) -> Unit,
    ratio: String,
    onRatio: (String) -> Unit,
    hideBars: Boolean,
    onHideBars: (Boolean) -> Unit,
    lightsOff: Boolean,
    onLightsOff: (Boolean) -> Unit,
    reduceMotion: Boolean,
) {
    val metrics = sidePanelMetrics(target, maxWidth, safeRight)
    val contentLeft = maxWidth - metrics.trailing - metrics.width
    val start = if (maxWidth.value > 0f) {
        ((contentLeft.value - maxWidth.value * 0.16f) / maxWidth.value).coerceIn(0f, 0.9f)
    } else 0f
    val mid = (start + (1f - start) * 0.45f).coerceIn(start, 1f)
    val stops = if (start > 0.001f) {
        arrayOf(
            0f to Color.Transparent,
            start to Color.Transparent,
            mid to Color.Black.copy(alpha = 0.42f),
            1f to Color.Black.copy(alpha = 0.84f),
        )
    } else {
        arrayOf(
            0f to Color.Transparent,
            mid to Color.Black.copy(alpha = 0.42f),
            1f to Color.Black.copy(alpha = 0.84f),
        )
    }
    Box(Modifier.fillMaxSize()) {
        Box(
            Modifier
                .fillMaxSize()
                .background(Brush.horizontalGradient(*stops))
                .pointerInput(onDismiss) {
                    detectTapGestures(onTap = { onDismiss() })
                },
        )
        Box(
            Modifier
                .align(Alignment.TopEnd)
                .padding(end = metrics.trailing)
                .width(metrics.width)
                .fillMaxHeight()
                .pointerInput(onDismiss) {
                    var total = 0f
                    detectHorizontalDragGestures(
                        onDragStart = { total = 0f },
                        onHorizontalDrag = { change, dragAmount ->
                            change.consume()
                            total += dragAmount
                        },
                        onDragEnd = { if (total > 60.dp.toPx()) onDismiss() },
                        onDragCancel = { total = 0f },
                    )
                },
        ) {
            when (target) {
                VideoPanel.Captions -> CaptionsSideContent(
                    modifier = Modifier.fillMaxSize(),
                    availableHeight = contentHeight,
                    en = en,
                    tracks = tracks,
                    trackId = trackId,
                    onTrack = onTrack,
                    captionLarge = captionLarge,
                    onCaptionLarge = onCaptionLarge,
                )
                VideoPanel.Speed -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    SpeedSideColumn(speed = speed, en = en, onSpeed = onSpeed)
                }
                VideoPanel.More -> MoreSideContent(
                    modifier = Modifier.fillMaxSize(),
                    en = en,
                    navBottom = navBottom,
                    canShare = canShare,
                    onShare = onShare,
                    canSearch = canSearch,
                    onSearch = onSearch,
                    ratio = ratio,
                    onRatio = onRatio,
                    autoplay = autoplay,
                    onAutoplay = onAutoplay,
                    loop = loop,
                    onLoop = onLoop,
                    mirror = mirror,
                    onMirror = onMirror,
                    hideBars = hideBars,
                    onHideBars = onHideBars,
                    lightsOff = lightsOff,
                    onLightsOff = onLightsOff,
                )
                VideoPanel.None -> Unit
            }
        }
    }
}

@Composable
private fun CaptionsSideContent(
    modifier: Modifier,
    availableHeight: Dp,
    en: Boolean,
    tracks: List<CueTrack>,
    trackId: String,
    onTrack: (String) -> Unit,
    captionLarge: Boolean,
    onCaptionLarge: () -> Unit,
) {
    val c = LocalXColors.current
    val fontScale = LocalDensity.current.fontScale
    val titleHeight = (22f * maxOf(1f, fontScale)).dp
    val reserved = titleHeight + 13.dp + 16.dp + 52.dp + 4.dp + 24.dp
    val maxList = maxOf(52.dp, availableHeight - reserved)
    val listHeight = minOf(52.dp * (tracks.size + 1).toFloat(), maxList)
    Box(modifier.padding(vertical = 12.dp), contentAlignment = Alignment.Center) {
        Column(Modifier.fillMaxWidth()) {
            Text(
                if (en) "Captions" else "字幕",
                color = Color.White.copy(alpha = 0.55f),
                fontSize = 13.sp,
                modifier = Modifier.padding(bottom = 13.dp),
            )
            Column(
                Modifier
                    .fillMaxWidth()
                    .height(listHeight)
                    .background(Color.Black.copy(alpha = 0.72f), RoundedCornerShape(12.dp))
                    .verticalScroll(rememberScrollState()),
            ) {
                CaptionChoiceRow(
                    label = if (en) "Off" else "关闭",
                    a11y = if (en) "Off" else "关闭",
                    selected = trackId == "off",
                    onClick = { onTrack("off") },
                )
                tracks.forEach { track ->
                    Box(
                        Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 16.dp)
                            .height(0.5.dp)
                            .background(Color.White.copy(alpha = 0.08f)),
                    )
                    CaptionChoiceRow(
                        label = captionDisplayLabel(tracks, track, en),
                        a11y = captionFullLabel(track, en),
                        selected = trackId == track.id,
                        onClick = { onTrack(track.id) },
                    )
                }
            }
            Spacer(Modifier.height(16.dp))
            Row(
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = 52.dp)
                    .background(Color.Black.copy(alpha = 0.72f), RoundedCornerShape(10.dp))
                    .toggleable(value = captionLarge, role = Role.Switch, onValueChange = { onCaptionLarge() })
                    .semantics { contentDescription = if (en) "Large captions" else "字幕大字号" }
                    .padding(horizontal = 16.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    if (en) "Large captions" else "字幕大字号",
                    color = Color.White,
                    fontSize = 15.sp,
                    modifier = Modifier.weight(1f),
                )
                Switch(
                    checked = captionLarge,
                    onCheckedChange = null,
                    colors = panelSwitchColors(c, dark = true),
                )
            }
        }
    }
}

@Composable
private fun CaptionChoiceRow(label: String, a11y: String, selected: Boolean, onClick: () -> Unit) {
    val c = LocalXColors.current
    Box(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 52.dp)
            .clickable(role = Role.Button, onClick = onClick)
            .semantics {
                contentDescription = a11y
                this.selected = selected
            }
            .padding(horizontal = 16.dp, vertical = 8.dp),
        contentAlignment = Alignment.CenterStart,
    ) {
        Text(
            label,
            color = if (selected) c.blue else Color.White,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
            fontSize = 15.sp,
            maxLines = 2,
        )
    }
}

@Composable
private fun MoreSideContent(
    modifier: Modifier,
    en: Boolean,
    navBottom: Dp,
    canShare: Boolean,
    onShare: () -> Unit,
    canSearch: Boolean,
    onSearch: () -> Unit,
    ratio: String,
    onRatio: (String) -> Unit,
    autoplay: Boolean,
    onAutoplay: (Boolean) -> Unit,
    loop: Boolean,
    onLoop: (Boolean) -> Unit,
    mirror: Boolean,
    onMirror: (Boolean) -> Unit,
    hideBars: Boolean,
    onHideBars: (Boolean) -> Unit,
    lightsOff: Boolean,
    onLightsOff: (Boolean) -> Unit,
) {
    Column(
        modifier
            .verticalScroll(rememberScrollState())
            .padding(top = 16.dp, bottom = maxOf(16.dp, navBottom + 12.dp)),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        if (canShare || canSearch) {
            QuickActionsRow(
                dark = true,
                boxSize = 52.dp,
                canShare = canShare,
                onShare = onShare,
                canSearch = canSearch,
                onSearch = onSearch,
                en = en,
            )
        }
        RatioSection(en = en, ratio = ratio, onRatio = onRatio)
        Column(
            Modifier
                .fillMaxWidth()
                .background(Color.Black.copy(alpha = 0.72f), RoundedCornerShape(12.dp)),
        ) {
            PanelToggleRow(Icons.Outlined.PlayCircleOutline, if (en) "Autoplay" else "自动开播", autoplay, onAutoplay, dark = true)
            PanelDivider(true)
            LoopControlRow(dark = true, loop = loop, onLoop = onLoop, en = en)
            PanelDivider(true)
            PanelToggleRow(Icons.Outlined.SwapHoriz, if (en) "Mirror" else "镜像翻转", mirror, onMirror, dark = true)
            PanelDivider(true)
            PanelToggleRow(Icons.Outlined.Fullscreen, if (en) "Crop black bars" else "隐藏黑边", hideBars, onHideBars, dark = true)
            PanelDivider(true)
            PanelToggleRow(Icons.Outlined.Lightbulb, if (en) "Lights off" else "关灯模式", lightsOff, onLightsOff, dark = true)
        }
    }
}

@Composable
private fun QuickActionsRow(
    dark: Boolean,
    boxSize: Dp,
    canShare: Boolean,
    onShare: () -> Unit,
    canSearch: Boolean,
    onSearch: () -> Unit,
    en: Boolean,
) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(18.dp),
        verticalAlignment = Alignment.Top,
    ) {
        if (canShare) {
            QuickActionButton(Icons.Outlined.Share, if (en) "Share" else "分享", dark, boxSize, onShare)
        }
        if (canSearch) {
            QuickActionButton(Icons.Outlined.Search, if (en) "Search danmaku" else "搜索弹幕", dark, boxSize, onSearch)
        }
    }
}

@Composable
private fun QuickActionButton(
    icon: ImageVector,
    label: String,
    dark: Boolean,
    boxSize: Dp,
    onClick: () -> Unit,
) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(14.dp)
    Column(
        Modifier
            .widthIn(min = 44.dp)
            .clickable(role = Role.Button, onClick = onClick)
            .semantics { contentDescription = label },
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Box(
            Modifier
                .size(boxSize)
                .background(if (dark) Color.White.copy(alpha = 0.14f) else c.surface, shape)
                .then(if (dark) Modifier else Modifier.border(0.5.dp, c.border, shape)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(icon, contentDescription = null, tint = if (dark) Color.White else c.text, modifier = Modifier.size(20.dp))
        }
        Text(
            label,
            color = if (dark) Color.White.copy(alpha = 0.9f) else c.secondary,
            fontSize = 12.sp,
            maxLines = 1,
            softWrap = false,
        )
    }
}

@Composable
private fun RatioSection(en: Boolean, ratio: String, onRatio: (String) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(
            if (en) "Aspect ratio" else "视频比例",
            color = Color.White.copy(alpha = 0.72f),
            fontSize = 13.sp,
            fontWeight = FontWeight.SemiBold,
        )
        Row(
            Modifier
                .fillMaxWidth()
                .heightIn(min = 52.dp)
                .background(Color.Black.copy(alpha = 0.72f), RoundedCornerShape(10.dp)),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            PanelChoiceCell(if (en) "Auto" else "自动", ratio == "auto", true, { onRatio("auto") }, Modifier.weight(1f))
            VDivider(true)
            PanelChoiceCell("4:3", ratio == "4:3", true, { onRatio("4:3") }, Modifier.weight(1f))
            VDivider(true)
            PanelChoiceCell("16:9", ratio == "16:9", true, { onRatio("16:9") }, Modifier.weight(1f))
        }
    }
}

@Composable
private fun PanelChoiceCell(
    label: String,
    selected: Boolean,
    dark: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val c = LocalXColors.current
    Box(
        modifier
            .heightIn(min = 52.dp)
            .clickable(role = Role.Button, onClick = onClick)
            .semantics {
                contentDescription = label
                this.selected = selected
            },
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            color = if (selected) c.blue else if (dark) Color.White.copy(alpha = 0.82f) else c.secondary,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
            fontSize = 14.sp,
            maxLines = 1,
            softWrap = false,
        )
    }
}

@Composable
private fun VDivider(dark: Boolean) {
    val c = LocalXColors.current
    Box(
        Modifier
            .width(0.5.dp)
            .height(18.dp)
            .background(if (dark) Color.White.copy(alpha = 0.2f) else c.border),
    )
}

@Composable
private fun PanelDivider(dark: Boolean) {
    val c = LocalXColors.current
    Box(
        Modifier
            .fillMaxWidth()
            .padding(start = 48.dp, end = 16.dp)
            .height(0.5.dp)
            .background(if (dark) Color.White.copy(alpha = 0.1f) else c.border),
    )
}

@Composable
private fun PanelToggleRow(
    icon: ImageVector?,
    title: String,
    checked: Boolean,
    onChange: (Boolean) -> Unit,
    dark: Boolean,
) {
    val c = LocalXColors.current
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 52.dp)
            .toggleable(value = checked, role = Role.Switch, onValueChange = onChange)
            .semantics { contentDescription = title }
            .padding(horizontal = 16.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) {
            Icon(
                icon,
                contentDescription = null,
                tint = if (dark) Color.White.copy(alpha = 0.92f) else c.text.copy(alpha = 0.86f),
                modifier = Modifier.size(22.dp),
            )
            Spacer(Modifier.width(10.dp))
        }
        Text(
            title,
            color = if (dark) Color.White else c.text,
            fontSize = 15.sp,
            modifier = Modifier.weight(1f),
        )
        Spacer(Modifier.width(8.dp))
        Switch(
            checked = checked,
            onCheckedChange = null,
            colors = panelSwitchColors(c, dark),
        )
    }
}

@Composable
private fun AdaptiveOptionRow(
    icon: ImageVector,
    title: String,
    dark: Boolean,
    options: @Composable () -> Unit,
) {
    val c = LocalXColors.current
    val fontScale = LocalDensity.current.fontScale
    if (fontScale >= 1.3f) {
        Column(
            Modifier
                .fillMaxWidth()
                .heightIn(min = 52.dp)
                .padding(horizontal = 16.dp, vertical = 6.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(
                    icon,
                    contentDescription = null,
                    tint = if (dark) Color.White.copy(alpha = 0.92f) else c.text.copy(alpha = 0.86f),
                    modifier = Modifier.size(22.dp),
                )
                Spacer(Modifier.width(10.dp))
                Text(
                    title,
                    color = if (dark) Color.White else c.text,
                    fontSize = 15.sp,
                    modifier = Modifier.weight(1f),
                )
            }
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically,
            ) { options() }
        }
    } else {
        Row(
            Modifier
                .fillMaxWidth()
                .heightIn(min = 52.dp)
                .padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(
                icon,
                contentDescription = null,
                tint = if (dark) Color.White.copy(alpha = 0.92f) else c.text.copy(alpha = 0.86f),
                modifier = Modifier.size(22.dp),
            )
            Spacer(Modifier.width(10.dp))
            Text(
                title,
                color = if (dark) Color.White else c.text,
                fontSize = 15.sp,
                maxLines = 1,
                modifier = Modifier.weight(1f),
            )
            Spacer(Modifier.width(8.dp))
            options()
        }
    }
}

@Composable
private fun LoopControlRow(dark: Boolean, loop: Boolean, onLoop: (Boolean) -> Unit, en: Boolean) {
    AdaptiveOptionRow(Icons.Outlined.Repeat, if (en) "Loop" else "循环播放", dark) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            InlineChoice(if (en) "This video" else "单集循环", loop, dark) { onLoop(true) }
            VDivider(dark)
            InlineChoice(if (en) "Off" else "不循环", !loop, dark) { onLoop(false) }
        }
    }
}

@Composable
private fun RatioControlRow(dark: Boolean, ratio: String, onRatio: (String) -> Unit, en: Boolean) {
    AdaptiveOptionRow(Icons.Outlined.AspectRatio, if (en) "Aspect ratio" else "视频比例", dark) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            InlineChoice(if (en) "Auto" else "自动", ratio == "auto", dark) { onRatio("auto") }
            VDivider(dark)
            InlineChoice("4:3", ratio == "4:3", dark) { onRatio("4:3") }
            VDivider(dark)
            InlineChoice("16:9", ratio == "16:9", dark) { onRatio("16:9") }
        }
    }
}

@Composable
private fun InlineChoice(label: String, selected: Boolean, dark: Boolean, onClick: () -> Unit) {
    val c = LocalXColors.current
    Box(
        Modifier
            .heightIn(min = 44.dp)
            .widthIn(min = 44.dp)
            .clickable(role = Role.Button, onClick = onClick)
            .semantics {
                contentDescription = label
                this.selected = selected
            }
            .padding(horizontal = 8.dp, vertical = 4.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            color = if (selected) c.blue else if (dark) Color.White.copy(alpha = 0.78f) else c.secondary,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
            fontSize = 14.sp,
            maxLines = 1,
            softWrap = false,
        )
    }
}

@Composable
private fun SpeedSettingRow(speed: Float, en: Boolean, onSpeed: (Float) -> Unit) {
    val c = LocalXColors.current
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 52.dp)
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            Icons.Outlined.Speed,
            contentDescription = null,
            tint = c.text.copy(alpha = 0.86f),
            modifier = Modifier.size(22.dp),
        )
        Spacer(Modifier.width(10.dp))
        Text(
            if (en) "Speed" else "倍速",
            color = c.text,
            fontSize = 15.sp,
            maxLines = 1,
        )
        Spacer(Modifier.width(8.dp))
        SpeedInlineSelector(speed, onSpeed, Modifier.weight(1f))
    }
}

@Composable
private fun SpeedInlineSelector(speed: Float, onSpeed: (Float) -> Unit, modifier: Modifier) {
    val c = LocalXColors.current
    val density = LocalDensity.current
    BoxWithConstraints(modifier.height(44.dp)) {
        val optionWidth = maxOf(44.dp, maxWidth / 4f)
        val scrollState = rememberScrollState()
        val optionPx = with(density) { optionWidth.roundToPx() }
        val viewportPx = with(density) { maxWidth.roundToPx() }
        val maxScroll = with(density) { (optionWidth * PLAYBACK_RATES.size.toFloat() - maxWidth).coerceAtLeast(0.dp).roundToPx() }
        LaunchedEffect(speed, maxWidth) {
            val selectedIdx = PLAYBACK_RATES.indexOfFirst { abs(it - speed) < 0.001f }
            val baseIdx = PLAYBACK_RATES.indexOf(1f)
            val targetIdx = if (speed < 1f && selectedIdx >= 0) selectedIdx else baseIdx
            var target = targetIdx * optionPx
            if (speed < 1f && selectedIdx >= 0) {
                target = targetIdx * optionPx - (viewportPx - optionPx) / 2
            }
            scrollState.scrollTo(target.coerceIn(0, maxScroll))
        }
        Row(
            Modifier
                .fillMaxWidth()
                .horizontalScroll(scrollState),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            PLAYBACK_RATES.forEachIndexed { idx, rate ->
                val selected = abs(rate - speed) < 0.001f
                Box(
                    Modifier
                        .width(optionWidth)
                        .height(44.dp)
                        .clickable(role = Role.Button, onClick = { onSpeed(rate) })
                        .semantics {
                            contentDescription = rateText(rate)
                            this.selected = selected
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    if (idx != 0) {
                        Box(
                            Modifier
                                .align(Alignment.CenterStart)
                                .width(0.5.dp)
                                .height(16.dp)
                                .background(c.border),
                        )
                    }
                    Text(
                        rateText(rate),
                        color = if (selected) c.blue else c.secondary,
                        fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                        fontSize = 14.sp,
                        maxLines = 1,
                        softWrap = false,
                    )
                }
            }
        }
    }
}

@Composable
private fun SpeedSideColumn(speed: Float, en: Boolean, onSpeed: (Float) -> Unit) {
    val c = LocalXColors.current
    Column(
        Modifier
            .width(128.dp)
            .background(Color.Black.copy(alpha = 0.82f), RoundedCornerShape(12.dp))
            .padding(vertical = 8.dp),
    ) {
        PLAYBACK_RATES.reversed().forEach { rate ->
            val selected = abs(rate - speed) < 0.001f
            Box(
                Modifier
                    .fillMaxWidth()
                    .height(48.dp)
                    .clickable(role = Role.Button, onClick = { onSpeed(rate) })
                    .semantics {
                        contentDescription = speedLabel(rate)
                        this.selected = selected
                    },
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    speedLabel(rate),
                    color = if (selected) c.blue else Color.White,
                    fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                    fontSize = 15.sp,
                )
            }
        }
    }
}

@Composable
private fun PlayerDrawer(
    modifier: Modifier,
    scrollState: ScrollState,
    en: Boolean,
    safeBottom: Dp,
    onShare: () -> Unit,
    canSearch: Boolean,
    onSearch: () -> Unit,
    speed: Float,
    onSpeed: (Float) -> Unit,
    autoplay: Boolean,
    onAutoplay: (Boolean) -> Unit,
    loop: Boolean,
    onLoop: (Boolean) -> Unit,
    hasCaptions: Boolean,
    captionsOn: Boolean,
    onToggleCaptions: () -> Unit,
    mirror: Boolean,
    onMirror: (Boolean) -> Unit,
    ratio: String,
    onRatio: (String) -> Unit,
    hideBars: Boolean,
    onHideBars: (Boolean) -> Unit,
    lightsOff: Boolean,
    onLightsOff: (Boolean) -> Unit,
    onDismiss: () -> Unit,
) {
    val c = LocalXColors.current
    val density = LocalDensity.current
    val handleZone = with(density) { 44.dp.toPx() }
    val threshold = with(density) { 60.dp.toPx() }
    Column(
        modifier
            .background(c.bgSoft, RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp))
            .pointerInput(onDismiss) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    val startY = down.position.y
                    val startX = down.position.x
                    val startAllowed = scrollState.value <= 0 || down.position.y <= handleZone
                    var endY = startY
                    var endX = startX
                    while (true) {
                        val event = awaitPointerEvent()
                        val change = event.changes.firstOrNull { it.id == down.id } ?: break
                        endY = change.position.y
                        endX = change.position.x
                        if (!change.pressed) break
                    }
                    val dy = endY - startY
                    val dx = endX - startX
                    if (startAllowed && dy > threshold && dy > abs(dx)) onDismiss()
                }
            },
    ) {
        Box(
            Modifier
                .fillMaxWidth()
                .padding(top = 8.dp, bottom = 6.dp),
            contentAlignment = Alignment.Center,
        ) {
            Box(
                Modifier
                    .size(width = 32.dp, height = 4.dp)
                    .background(c.borderStrong, CircleShape),
            )
        }
        Column(
            Modifier
                .fillMaxWidth()
                .weight(1f)
                .verticalScroll(scrollState)
                .padding(horizontal = 16.dp)
                .padding(bottom = maxOf(16.dp, safeBottom + 12.dp)),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            QuickActionsRow(
                dark = false,
                boxSize = 48.dp,
                canShare = true,
                onShare = onShare,
                canSearch = canSearch,
                onSearch = onSearch,
                en = en,
            )
            Column(
                Modifier
                    .fillMaxWidth()
                    .background(c.surface, RoundedCornerShape(12.dp))
                    .border(0.5.dp, c.border, RoundedCornerShape(12.dp)),
            ) {
                SpeedSettingRow(speed, en, onSpeed)
                PanelDivider(false)
                PanelToggleRow(Icons.Outlined.PlayCircleOutline, if (en) "Autoplay" else "自动开播", autoplay, onAutoplay, dark = false)
                PanelDivider(false)
                LoopControlRow(dark = false, loop = loop, onLoop = onLoop, en = en)
                if (hasCaptions) {
                    PanelDivider(false)
                    PanelToggleRow(
                        Icons.Outlined.ClosedCaption,
                        if (en) "Captions" else "字幕",
                        captionsOn,
                        { onToggleCaptions() },
                        dark = false,
                    )
                }
                PanelDivider(false)
                PanelToggleRow(Icons.Outlined.SwapHoriz, if (en) "Mirror" else "镜像翻转", mirror, onMirror, dark = false)
                PanelDivider(false)
                RatioControlRow(dark = false, ratio = ratio, onRatio = onRatio, en = en)
                PanelDivider(false)
                PanelToggleRow(Icons.Outlined.Fullscreen, if (en) "Crop black bars" else "隐藏黑边", hideBars, onHideBars, dark = false)
                PanelDivider(false)
                PanelToggleRow(Icons.Outlined.Lightbulb, if (en) "Lights off" else "关灯模式", lightsOff, onLightsOff, dark = false)
            }
        }
    }
}

@Composable
private fun PlayerSpeedColumn(
    speed: Float,
    en: Boolean,
    onSpeed: (Float) -> Unit,
    modifier: Modifier = Modifier,
) {
    val c = LocalXColors.current
    Column(
        modifier
            .width(128.dp)
            .background(Color.Black.copy(alpha = 0.82f), RoundedCornerShape(12.dp))
            .padding(vertical = 8.dp),
    ) {
        PLAYBACK_RATES.reversed().forEach { rate ->
            TextButton(
                onClick = { onSpeed(rate) },
                modifier = Modifier.fillMaxWidth().height(48.dp),
            ) {
                Text(
                    speedLabel(rate),
                    color = if (speed == rate) c.blue else Color.White,
                    fontWeight = if (speed == rate) FontWeight.SemiBold else FontWeight.Normal,
                    fontSize = 15.sp,
                )
            }
        }
    }
}

@Composable
private fun CueMenu(
    kindLyrics: Boolean,
    tracks: List<CueTrack>,
    trackId: String,
    open: Boolean,
    setOpen: (Boolean) -> Unit,
    onTrack: (String) -> Unit,
    en: Boolean,
    overlay: Boolean = false,
) {
    if (tracks.isEmpty()) return
    val c = LocalXColors.current
    val label = if (kindLyrics) (if (en) "Lyrics" else "歌词") else (if (en) "Captions" else "字幕")
    Box {
        TextButton(
            onClick = { setOpen(!open) },
            modifier = Modifier.height(40.dp).semantics { contentDescription = label },
        ) {
            Text(label, color = if (overlay) Color.White else c.blue, fontWeight = FontWeight.SemiBold, fontSize = 13.sp)
        }
        DropdownMenu(expanded = open, onDismissRequest = { setOpen(false) }) {
            DropdownMenuItem(
                text = { Text(if (en) "Off" else "关闭") },
                onClick = {
                    onTrack("off")
                    setOpen(false)
                },
            )
            tracks.forEach { track ->
                val source = if (track.kind == "sidecar") (if (en) "Sidecar" else "侧车") else (if (en) "Embedded" else "内嵌")
                val mark = if (trackId == track.id) "● " else ""
                val lang = track.lang?.takeIf { it.isNotBlank() }?.let { " · $it" }.orEmpty()
                DropdownMenuItem(
                    text = { Text("$mark${track.label}$lang · $source") },
                    onClick = {
                        onTrack(track.id)
                        setOpen(false)
                    },
                )
            }
        }
    }
}

@Composable
private fun PlayerTimeline(
    position: Long,
    duration: Long,
    sliderColors: androidx.compose.material3.SliderColors,
    onSeek: (Long) -> Unit,
    muted: Boolean,
    showTimes: Boolean = true,
    onVideo: Boolean = false,
) {
    val c = LocalXColors.current
    val color = if (onVideo) Color.White else if (muted) c.tertiary else c.text
    val track = if (onVideo) Color.White.copy(alpha = 0.32f) else c.border
    val seekBar: @Composable (Modifier) -> Unit = { modifier ->
        PlayerSeekBar(
            position = position,
            duration = duration,
            accent = c.blue,
            track = track,
            enabled = duration > 0,
            onSeek = onSeek,
            contentDescription = if (LocalAppLocale.current == "en") "Seek" else "进度",
            modifier = modifier,
        )
    }
    if (!showTimes) {
        seekBar(Modifier.fillMaxWidth())
        return
    }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(
            formatPlayerTime(position),
            color = color,
            fontSize = 12.sp,
            modifier = Modifier.widthIn(min = 40.dp),
        )
        seekBar(Modifier.weight(1f).padding(horizontal = 8.dp))
        Text(
            formatPlayerTime(duration),
            color = color,
            fontSize = 12.sp,
            modifier = Modifier.widthIn(min = 40.dp),
            textAlign = TextAlign.End,
        )
    }
}

@Composable
private fun PlayerSeekBar(
    position: Long,
    duration: Long,
    accent: Color,
    track: Color,
    enabled: Boolean,
    onSeek: (Long) -> Unit,
    contentDescription: String,
    modifier: Modifier = Modifier,
) {
    val fraction = if (duration > 0) {
        (position.toFloat() / duration.toFloat()).coerceIn(0f, 1f)
    } else {
        0f
    }
    BoxWithConstraints(
        modifier
            .heightIn(min = 48.dp)
            .fillMaxWidth()
            .progressSemantics(
                value = if (duration > 0) position.toFloat() else 0f,
                valueRange = 0f..max(1L, duration).toFloat(),
            )
            .semantics { this.contentDescription = contentDescription }
            .pointerInput(duration, enabled) {
                if (!enabled) return@pointerInput
                awaitEachGesture {
                    val down = awaitFirstDown()
                    fun at(x: Float): Long {
                        val frac = (x / size.width.coerceAtLeast(1f)).coerceIn(0f, 1f)
                        return (frac * duration).toLong().coerceIn(0L, duration)
                    }
                    onSeek(at(down.position.x))
                    down.consume()
                    while (true) {
                        val event = awaitPointerEvent()
                        val change = event.changes.firstOrNull() ?: break
                        onSeek(at(change.position.x))
                        change.consume()
                        if (!change.pressed) break
                    }
                }
            },
        contentAlignment = Alignment.CenterStart,
    ) {
        Box(
            Modifier
                .fillMaxWidth()
                .height(3.dp)
                .background(track, RoundedCornerShape(50)),
        )
        Box(
            Modifier
                .fillMaxWidth(fraction.coerceAtLeast(0.001f))
                .height(3.dp)
                .background(accent, RoundedCornerShape(50)),
        )
        Box(
            Modifier
                .offset { IntOffset(((maxWidth - 14.dp) * fraction).roundToPx(), 0) }
                .size(14.dp)
                .background(accent, CircleShape),
        )
    }
}

private fun resolvedDurationMs(player: Player, position: Long): Long {
    val playerDuration = player.duration
    val fromPlayer = if (playerDuration != C.TIME_UNSET && playerDuration > 0) playerDuration else 0L
    return maxOf(fromPlayer, HlsPlaylist.lastDurationMs, position.coerceAtLeast(0))
}

private fun speedLabel(rate: Float): String {
    return if (rate % 1f == 0f) "${rate.toInt()}.0x" else "${rate}x"
}

@Composable
private fun PlayerGestureHudCard(
    item: PlayerGestureHud,
    blue: Color,
    modifier: Modifier = Modifier,
) {
    Box(
        modifier
            .background(Color.Black.copy(alpha = 0.62f), RoundedCornerShape(12.dp))
            .padding(horizontal = 18.dp, vertical = 14.dp),
        contentAlignment = Alignment.Center,
    ) {
        when (item) {
            is PlayerGestureHud.Seek -> {
                val fraction = if (item.durationMs > 0) {
                    (item.currentMs.toFloat() / item.durationMs.toFloat()).coerceIn(0f, 1f)
                } else {
                    0f
                }
                val sign = if (item.deltaMs >= 0) "+" else "−"
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(
                        "$sign${abs(item.deltaMs / 1000)}s",
                        color = Color.White,
                        fontSize = 20.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                    Text(
                        "${formatPlayerTime(item.currentMs)} / ${formatPlayerTime(item.durationMs)}",
                        color = Color.White,
                        fontSize = 13.sp,
                    )
                    Box(
                        Modifier
                            .padding(top = 8.dp)
                            .width(188.dp)
                            .height(4.dp)
                            .background(Color.White.copy(alpha = 0.22f), RoundedCornerShape(50)),
                    ) {
                        Box(
                            Modifier
                                .fillMaxHeight()
                                .fillMaxWidth(fraction)
                                .background(blue, RoundedCornerShape(50)),
                        )
                    }
                }
            }
            is PlayerGestureHud.Volume -> {
                MeterHud(
                    icon = if (item.value < 0.01f) Icons.Outlined.VolumeOff else Icons.AutoMirrored.Outlined.VolumeUp,
                    progress = item.value,
                    label = "${(item.value * 100).roundToInt()}%",
                    blue = blue,
                )
            }
            is PlayerGestureHud.Brightness -> {
                MeterHud(
                    icon = Icons.Outlined.Lightbulb,
                    progress = item.value,
                    label = "${(item.value * 100).roundToInt()}%",
                    blue = blue,
                )
            }
        }
    }
}

@Composable
private fun MeterHud(
    icon: ImageVector,
    progress: Float,
    label: String,
    blue: Color,
) {
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Icon(icon, contentDescription = null, tint = Color.White, modifier = Modifier.size(18.dp))
        Box(
            Modifier
                .padding(top = 10.dp)
                .width(8.dp)
                .height(88.dp)
                .background(Color.White.copy(alpha = 0.22f), RoundedCornerShape(50)),
            contentAlignment = Alignment.BottomCenter,
        ) {
            Box(
                Modifier
                    .fillMaxWidth()
                    .height((88.dp * progress.coerceIn(0f, 1f)))
                    .background(blue, RoundedCornerShape(50)),
            )
        }
        Text(
            label,
            color = Color.White,
            fontSize = 13.sp,
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.padding(top = 10.dp),
        )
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
