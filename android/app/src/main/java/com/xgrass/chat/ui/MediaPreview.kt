package com.xgrass.chat.ui

import android.app.Activity
import android.content.Context
import android.content.pm.ActivityInfo
import android.graphics.Color as AndroidColor
import android.provider.Settings
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Replay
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
import androidx.compose.material.icons.outlined.Tune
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
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupProperties
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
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
    var showUnlock by remember(prepared) { mutableStateOf(false) }
    var speed by remember(prepared) { mutableFloatStateOf(1f) }
    var volume by remember(prepared) { mutableFloatStateOf(1f) }
    var speedMenu by remember { mutableStateOf(false) }
    var settingsOpen by remember { mutableStateOf(false) }
    var settingsMore by remember { mutableStateOf(false) }
    val playerPrefs = remember { context.getSharedPreferences("xgrass.player", Context.MODE_PRIVATE) }
    var mirror by remember { mutableStateOf(playerPrefs.getBoolean("mirror", false)) }
    var loop by remember { mutableStateOf(playerPrefs.getBoolean("loop", false)) }
    var autoplay by remember { mutableStateOf(playerPrefs.getBoolean("autoplay", false)) }
    var playbackMode by remember { mutableStateOf(playerPrefs.getString("playbackMode", "pause") ?: "pause") }
    var ratio by remember { mutableStateOf(playerPrefs.getString("ratio", "auto") ?: "auto") }
    var hideBars by remember { mutableStateOf(playerPrefs.getBoolean("hideBars", false)) }
    var lightsOff by remember { mutableStateOf(playerPrefs.getBoolean("lightsOff", false)) }
    var captionLarge by remember { mutableStateOf(playerPrefs.getBoolean("captionLarge", false)) }
    fun persistChrome() {
        playerPrefs.edit()
            .putBoolean("mirror", mirror)
            .putBoolean("loop", loop)
            .putBoolean("autoplay", autoplay)
            .putString("playbackMode", playbackMode)
            .putString("ratio", ratio)
            .putBoolean("hideBars", hideBars)
            .putBoolean("lightsOff", lightsOff)
            .putBoolean("captionLarge", captionLarge)
            .apply()
    }
    var cueMenu by remember { mutableStateOf(false) }
    var coverExpanded by remember(prepared) { mutableStateOf(true) }
    var hud by remember { mutableStateOf<String?>(null) }
    var dragStartX by remember { mutableFloatStateOf(0f) }
    var tracks by remember(prepared) { mutableStateOf<List<CueTrack>>(emptyList()) }
    var trackId by remember(prepared) { mutableStateOf("off") }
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
        ExoPlayer.Builder(context).build().apply { repeatMode = Player.REPEAT_MODE_OFF }
    }
    DisposableEffect(player) {
        onDispose { runCatching { player.release() } }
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
            position = player.currentPosition.coerceAtLeast(0)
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
    LaunchedEffect(mirror, loop, autoplay, playbackMode, ratio, hideBars, lightsOff, captionLarge) {
        persistChrome()
    }
    LaunchedEffect(showControls, playing, locked, isVideo, cueMenu, speedMenu, settingsOpen, danmakuSearch.open) {
        if (!isVideo || !showControls || !playing || locked || cueMenu || speedMenu || settingsOpen || danmakuSearch.open) {
            return@LaunchedEffect
        }
        delay(3_000)
        showControls = false
    }
    LaunchedEffect(cuePath) {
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
    DisposableEffect(fullscreen, isVideo) {
        val activity = context as? Activity
        if (activity != null && isVideo) {
            val window = activity.window
            val controller = WindowCompat.getInsetsController(window, window.decorView)
            if (fullscreen) {
                restoreOrientation.intValue = activity.requestedOrientation
                activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                controller.hide(WindowInsetsCompat.Type.systemBars())
                controller.systemBarsBehavior =
                    WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            } else {
                activity.requestedOrientation = restoreOrientation.intValue
                controller.show(WindowInsetsCompat.Type.systemBars())
            }
        }
        onDispose {
            val restoreActivity = context as? Activity
            restoreActivity?.requestedOrientation = restoreOrientation.intValue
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
    val chromeVisible = !isVideo || (!locked && (showControls || !playing))

    Box(Modifier.fillMaxSize().background(if (isVideo && lightsOff) Color.Black else c.bg)) {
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
                update = { view ->
                    view.player = player
                    view.resizeMode = when {
                        hideBars -> AspectRatioFrameLayout.RESIZE_MODE_ZOOM
                        ratio != "auto" -> AspectRatioFrameLayout.RESIZE_MODE_FILL
                        else -> AspectRatioFrameLayout.RESIZE_MODE_FIT
                    }
                    view.scaleX = if (mirror) -1f else 1f
                },
            )
            DanmakuOverlay(
                items = danmakuItems,
                timeSec = timeSec,
                playing = playing,
                enabled = danmakuOn,
                reduceMotion = reduceMotion,
            )
            if (lyrics.current.isNotBlank()) {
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
                        .padding(bottom = if (chromeVisible && !locked) 132.dp else 28.dp)
                        .background(c.bg.copy(alpha = 0.55f), RoundedCornerShape(8.dp))
                        .padding(horizontal = 12.dp, vertical = 6.dp),
                )
            }
            Box(
                Modifier.fillMaxSize()
                    .pointerInput(locked, speed, fullscreen) {
                        detectTapGestures(
                            onTap = {
                                when {
                                    locked -> showUnlock = !showUnlock
                                    speedMenu || settingsOpen || cueMenu -> {
                                        speedMenu = false
                                        settingsOpen = false
                                        settingsMore = false
                                        cueMenu = false
                                    }
                                    else -> togglePlay()
                                }
                            },
                            onDoubleTap = { if (!locked) toggleFullscreen() },
                            onPress = {
                                if (locked) return@detectTapGestures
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
                                    volume = next
                                    hud = if (en) "Volume ${(next * 100).toInt()}%" else "音量 ${(next * 100).toInt()}%"
                                }
                            },
                        )
                    },
            ) {}
        } else {
            Column(Modifier.fillMaxSize().safeDrawingPadding()) {
                MediaTopBar(
                    title = null,
                    en = en,
                    onBack = onBack,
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

        val overlayOpen = speedMenu || settingsOpen || cueMenu
        if (isVideo && chromeVisible && !(overlayOpen && fullscreen)) {
            MediaTopBar(
                title = prepared.displayName,
                en = en,
                onBack = { if (fullscreen) setFullscreen(false) else onBack() },
                onShare = onShare,
                onMore = {
                    settingsOpen = !settingsOpen
                    settingsMore = false
                    speedMenu = false
                    cueMenu = false
                    showControls = true
                },
                modifier = Modifier.align(Alignment.TopStart),
            )
            VideoDock(
                    position = position,
                    duration = duration,
                    playing = playing,
                    ended = ended,
                    landscape = fullscreen,
                    speed = speed,
                    speedMenu = speedMenu,
                    setSpeedMenu = {
                        speedMenu = it
                        if (it) {
                            settingsOpen = false
                            cueMenu = false
                        }
                        showControls = true
                    },
                    cueMenu = cueMenu,
                    setCueMenu = {
                        cueMenu = it
                        if (it) {
                            speedMenu = false
                            settingsOpen = false
                        }
                        showControls = true
                    },
                    tracks = captionTracks,
                    trackId = trackId,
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
                    onSeek = { seekToMs(it) },
                    onTogglePlay = { togglePlay() },
                    onFullscreen = { toggleFullscreen() },
                    errorText = errorText,
                    modifier = Modifier.align(Alignment.BottomCenter),
                )
        }

        if (isVideo && fullscreen && !(overlayOpen && fullscreen) && (chromeVisible || (locked && showUnlock))) {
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
                        settingsOpen = false
                        settingsMore = false
                        cueMenu = false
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

        if (isVideo) {
            PlayerOverlays(
                landscape = fullscreen,
                speed = speed,
                speedOpen = speedMenu,
                onSpeed = { applySpeed(it) },
                cueOpen = cueMenu,
                tracks = captionTracks,
                trackId = trackId,
                onTrack = { trackId = it },
                settingsOpen = settingsOpen,
                settingsMore = settingsMore,
                setSettingsMore = { settingsMore = it },
                mirror = mirror,
                loop = loop,
                playbackMode = playbackMode,
                ratio = ratio,
                hideBars = hideBars,
                lightsOff = lightsOff,
                autoplay = autoplay,
                onMirror = { mirror = it },
                onLoop = { loop = it },
                onAutoplay = { autoplay = it },
                onPlaybackMode = { playbackMode = it },
                onRatio = { ratio = it },
                onHideBars = { hideBars = it },
                onLightsOff = { lightsOff = it },
                captionLarge = captionLarge,
                onCaptionLarge = { captionLarge = it },
                canSearchDanmaku = cuePath != null,
                onDanmakuSettings = {
                    settingsOpen = false
                    danmakuSearch.openSearch()
                },
                en = en,
                onDismiss = {
                    speedMenu = false
                    settingsOpen = false
                    settingsMore = false
                    cueMenu = false
                },
            )
        }
        DanmakuSearchDialog(state = danmakuSearch, en = en)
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
    onShare: () -> Unit,
    onMore: (() -> Unit)? = null,
    modifier: Modifier = Modifier,
) {
    val c = LocalXColors.current
    val tint = if (onMore != null) Color.White else c.text
    Row(
        modifier
            .fillMaxWidth()
            .safeDrawingPadding()
            .background(
                androidx.compose.ui.graphics.Brush.verticalGradient(
                    listOf(
                        if (onMore != null) Color.Black.copy(alpha = 0.55f) else c.bg.copy(alpha = 0.72f),
                        androidx.compose.ui.graphics.Color.Transparent,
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
        IconButton(onClick = onShare, modifier = Modifier.size(48.dp)) {
            Icon(Icons.Outlined.Share, if (en) "Share" else "分享", tint = tint)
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
    speedMenu: Boolean,
    setSpeedMenu: (Boolean) -> Unit,
    cueMenu: Boolean,
    setCueMenu: (Boolean) -> Unit,
    tracks: List<CueTrack>,
    trackId: String,
    danmakuOn: Boolean,
    hasDanmaku: Boolean,
    onDanmaku: (Boolean) -> Unit,
    canSearch: Boolean,
    searchOpen: Boolean,
    onSearch: () -> Unit,
    sliderColors: androidx.compose.material3.SliderColors,
    en: Boolean,
    onSeek: (Long) -> Unit,
    onTogglePlay: () -> Unit,
    onFullscreen: () -> Unit,
    errorText: String?,
    modifier: Modifier = Modifier,
) {
    val c = LocalXColors.current
    val onVideo = Color.White
    Column(
        modifier
            .fillMaxWidth()
            .background(
                androidx.compose.ui.graphics.Brush.verticalGradient(
                    listOf(Color.Transparent, Color.Black.copy(alpha = 0.78f)),
                ),
            )
            .padding(start = 12.dp, end = 12.dp, top = 4.dp, bottom = 8.dp),
    ) {
        PlayerTimeline(position, duration, sliderColors, onSeek, muted = false, showTimes = landscape, onVideo = true)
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
            if (landscape && canSearch) {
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
            if (landscape) {
                if (tracks.isNotEmpty()) {
                    TextButton(
                        onClick = { setCueMenu(!cueMenu) },
                        modifier = Modifier.height(48.dp).semantics {
                            contentDescription = if (en) "Captions" else "字幕"
                        },
                    ) {
                        Text(
                            if (en) "Captions" else "字幕",
                            color = if (cueMenu || trackId != "off") c.blue else onVideo,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 13.sp,
                        )
                    }
                }
                TextButton(
                    onClick = { setSpeedMenu(!speedMenu) },
                    modifier = Modifier.height(48.dp).semantics {
                        contentDescription = if (en) "Speed" else "倍速"
                    },
                ) {
                    Text(
                        if (speed == 1f) (if (en) "Speed" else "倍速") else speedLabel(speed),
                        color = if (speedMenu) c.blue else onVideo,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 13.sp,
                    )
                }
            } else {
                Text(
                    "${formatPlayerTime(position)} / ${formatPlayerTime(duration)}",
                    color = onVideo,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium,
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

@Composable
private fun PlayerOverlays(
    landscape: Boolean,
    speed: Float,
    speedOpen: Boolean,
    onSpeed: (Float) -> Unit,
    cueOpen: Boolean,
    tracks: List<CueTrack>,
    trackId: String,
    onTrack: (String) -> Unit,
    settingsOpen: Boolean,
    settingsMore: Boolean,
    setSettingsMore: (Boolean) -> Unit,
    mirror: Boolean,
    loop: Boolean,
    playbackMode: String,
    ratio: String,
    hideBars: Boolean,
    lightsOff: Boolean,
    autoplay: Boolean,
    onMirror: (Boolean) -> Unit,
    onLoop: (Boolean) -> Unit,
    onAutoplay: (Boolean) -> Unit,
    onPlaybackMode: (String) -> Unit,
    onRatio: (String) -> Unit,
    onHideBars: (Boolean) -> Unit,
    onLightsOff: (Boolean) -> Unit,
    captionLarge: Boolean,
    onCaptionLarge: (Boolean) -> Unit,
    canSearchDanmaku: Boolean,
    onDanmakuSettings: () -> Unit,
    en: Boolean,
    onDismiss: () -> Unit,
) {
    val open = speedOpen || cueOpen || settingsOpen
    if (!open) return
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val panelWidth = (maxWidth * 0.44f).coerceIn(280.dp, 360.dp)
        Box(
            Modifier
                .fillMaxSize()
                .background(Color.Black.copy(alpha = 0.18f))
                .clickable(onClick = onDismiss),
        )
        if (speedOpen && landscape) {
            PlayerSpeedColumn(
                speed = speed,
                en = en,
                onSpeed = onSpeed,
                modifier = Modifier
                    .align(Alignment.CenterEnd)
                    .padding(end = 10.dp)
                    .clickable {},
            )
        }
        if (cueOpen && landscape) {
            PlayerCaptionsPanel(
                tracks = tracks,
                trackId = trackId,
                onTrack = onTrack,
                captionLarge = captionLarge,
                onCaptionLarge = onCaptionLarge,
                en = en,
                modifier = Modifier
                    .align(Alignment.CenterEnd)
                    .padding(end = 10.dp)
                    .width(panelWidth)
                    .clickable {},
            )
        }
        if (settingsOpen) {
            PlayerSettingsPanel(
                landscape = landscape,
                more = settingsMore,
                setMore = setSettingsMore,
                speed = speed,
                onSpeed = onSpeed,
                tracks = tracks,
                trackId = trackId,
                onTrack = onTrack,
                mirror = mirror,
                loop = loop,
                playbackMode = playbackMode,
                ratio = ratio,
                hideBars = hideBars,
                lightsOff = lightsOff,
                autoplay = autoplay,
                onMirror = onMirror,
                onLoop = onLoop,
                onAutoplay = onAutoplay,
                onPlaybackMode = onPlaybackMode,
                onRatio = onRatio,
                onHideBars = onHideBars,
                onLightsOff = onLightsOff,
                canSearchDanmaku = canSearchDanmaku,
                onDanmakuSettings = onDanmakuSettings,
                en = en,
                modifier = if (landscape) {
                    Modifier.align(Alignment.CenterEnd).padding(end = 10.dp).width(panelWidth)
                } else {
                    Modifier.align(Alignment.BottomCenter).fillMaxWidth().navigationBarsPadding()
                },
            )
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
private fun PlayerCaptionsPanel(
    tracks: List<CueTrack>,
    trackId: String,
    onTrack: (String) -> Unit,
    captionLarge: Boolean,
    onCaptionLarge: (Boolean) -> Unit,
    en: Boolean,
    modifier: Modifier = Modifier,
) {
    val c = LocalXColors.current
    val switchColors = overlaySwitchColors(c.blue)
    Column(
        modifier
            .background(Color.Black.copy(alpha = 0.82f), RoundedCornerShape(12.dp))
            .padding(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(
            if (en) "Captions" else "字幕",
            color = Color.White.copy(alpha = 0.55f),
            fontSize = 13.sp,
        )
        Column(
            Modifier
                .fillMaxWidth()
                .background(Color.White.copy(alpha = 0.06f), RoundedCornerShape(10.dp)),
        ) {
            CaptionRow(if (en) "Off" else "关闭", trackId == "off", c.blue) { onTrack("off") }
            tracks.forEach { track ->
                CaptionRow(track.label, trackId == track.id, c.blue) { onTrack(track.id) }
            }
        }
        OverlayToggleRow(
            icon = null,
            title = if (en) "Large captions" else "字幕大字号",
            on = captionLarge,
            colors = switchColors,
            onClick = { onCaptionLarge(!captionLarge) },
        )
    }
}

@Composable
private fun CaptionRow(title: String, selected: Boolean, accent: Color, onClick: () -> Unit) {
    TextButton(onClick = onClick, modifier = Modifier.fillMaxWidth().height(48.dp)) {
        Text(
            title,
            color = if (selected) accent else Color.White,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
            fontSize = 15.sp,
            modifier = Modifier.fillMaxWidth(),
            textAlign = TextAlign.Start,
        )
    }
}

@Composable
private fun PlayerSettingsPanel(
    landscape: Boolean,
    more: Boolean,
    setMore: (Boolean) -> Unit,
    speed: Float,
    onSpeed: (Float) -> Unit,
    tracks: List<CueTrack>,
    trackId: String,
    onTrack: (String) -> Unit,
    mirror: Boolean,
    loop: Boolean,
    playbackMode: String,
    ratio: String,
    hideBars: Boolean,
    lightsOff: Boolean,
    autoplay: Boolean,
    onMirror: (Boolean) -> Unit,
    onLoop: (Boolean) -> Unit,
    onAutoplay: (Boolean) -> Unit,
    onPlaybackMode: (String) -> Unit,
    onRatio: (String) -> Unit,
    onHideBars: (Boolean) -> Unit,
    onLightsOff: (Boolean) -> Unit,
    canSearchDanmaku: Boolean,
    onDanmakuSettings: () -> Unit,
    en: Boolean,
    modifier: Modifier = Modifier,
) {
    val c = LocalXColors.current
    val switchColors = overlaySwitchColors(c.blue)
    val shape = if (landscape) {
        RoundedCornerShape(12.dp)
    } else {
        RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp)
    }
    Column(
        modifier
            .background(Color.Black.copy(alpha = 0.82f), shape)
            .padding(horizontal = 16.dp, vertical = if (landscape) 10.dp else 8.dp)
            .clickable {},
    ) {
        if (more) {
            OverlayRow(
                icon = Icons.Outlined.ChevronLeft,
                title = if (en) "Back" else "返回",
                onClick = { setMore(false) },
            )
            OverlaySection(if (en) "Playback" else "播放方式") {
                Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                    TextChoice(if (en) "Play next" else "自动切集", playbackMode == "continue", c.blue) { onPlaybackMode("continue") }
                    TextChoice(if (en) "Pause when finished" else "播完暂停", playbackMode == "pause", c.blue) { onPlaybackMode("pause") }
                }
            }
            OverlaySection(if (en) "Aspect ratio" else "视频比例") {
                Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                    TextChoice(if (en) "Auto" else "自动", ratio == "auto", c.blue) { onRatio("auto") }
                    TextChoice("4:3", ratio == "4:3", c.blue) { onRatio("4:3") }
                    TextChoice("16:9", ratio == "16:9", c.blue) { onRatio("16:9") }
                }
            }
            OverlaySection(if (en) "Other" else "其他设置") {
                OverlayCheckRow(if (en) "Crop black bars" else "隐藏黑边", hideBars, onHideBars)
                OverlayCheckRow(if (en) "Lights off" else "关灯模式", lightsOff, onLightsOff)
                OverlayToggleRow(
                    icon = Icons.Outlined.SkipNext,
                    title = if (en) "Autoplay" else "自动开播",
                    on = autoplay,
                    colors = switchColors,
                    onClick = { onAutoplay(!autoplay) },
                )
            }
        } else {
            if (!landscape) {
                OverlayRow(
                    icon = Icons.Outlined.Speed,
                    title = if (en) "Speed" else "倍速",
                    trailing = {
                        Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                            PLAYBACK_RATES.filter { it >= 1f }.forEach { rate ->
                                TextChoice(speedLabel(rate), speed == rate, c.blue) { onSpeed(rate) }
                            }
                        }
                    },
                )
            }
            OverlayToggleRow(
                icon = Icons.Outlined.SkipNext,
                title = if (en) "Play next" else "自动连播",
                on = playbackMode == "continue",
                colors = switchColors,
                onClick = { onPlaybackMode(if (playbackMode == "continue") "pause" else "continue") },
            )
            OverlayRow(
                icon = Icons.Outlined.Repeat,
                title = if (en) "Loop" else "循环播放",
                trailing = {
                    Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        TextChoice(if (en) "This video" else "单集循环", loop, c.blue) { onLoop(true) }
                        TextChoice(if (en) "Off" else "不循环", !loop, c.blue) { onLoop(false) }
                    }
                },
            )
            if (!landscape && tracks.isNotEmpty()) {
                OverlayToggleRow(
                    icon = Icons.Outlined.ClosedCaption,
                    title = if (en) "Captions" else "字幕",
                    on = trackId != "off",
                    colors = switchColors,
                    onClick = { onTrack(if (trackId == "off") tracks.first().id else "off") },
                )
            }
            if (canSearchDanmaku) {
                OverlayChevronRow(
                    icon = Icons.Outlined.ChatBubbleOutline,
                    title = if (en) "Danmaku settings" else "弹幕设置",
                    onClick = onDanmakuSettings,
                )
            }
            OverlayToggleRow(
                icon = Icons.Outlined.SwapHoriz,
                title = if (en) "Mirror" else "镜像翻转",
                on = mirror,
                colors = switchColors,
                onClick = { onMirror(!mirror) },
            )
            OverlayChevronRow(
                icon = Icons.Outlined.Tune,
                title = if (en) "More playback settings" else "更多播放设置",
                onClick = { setMore(true) },
            )
        }
    }
}

@Composable
private fun overlaySwitchColors(blue: Color) = SwitchDefaults.colors(
    checkedTrackColor = blue,
    checkedThumbColor = Color.White,
    uncheckedTrackColor = Color.White.copy(alpha = 0.28f),
    uncheckedThumbColor = Color.White,
    uncheckedBorderColor = Color.Transparent,
)

@Composable
private fun OverlaySection(title: String, content: @Composable () -> Unit) {
    Column(Modifier.padding(vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(title, color = Color.White.copy(alpha = 0.55f), fontSize = 12.sp, fontWeight = FontWeight.Medium)
        content()
    }
}

@Composable
private fun OverlayRow(
    icon: ImageVector?,
    title: String,
    onClick: (() -> Unit)? = null,
    trailing: @Composable () -> Unit = {},
) {
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 50.dp)
            .then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier)
            .padding(vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        if (icon != null) {
            Icon(icon, contentDescription = null, tint = Color.White.copy(alpha = 0.92f), modifier = Modifier.size(22.dp))
        }
        Text(title, color = Color.White, fontSize = 15.sp, maxLines = 1)
        Spacer(Modifier.weight(1f))
        trailing()
    }
}

@Composable
private fun OverlayToggleRow(
    icon: ImageVector?,
    title: String,
    on: Boolean,
    colors: androidx.compose.material3.SwitchColors,
    onClick: () -> Unit,
) {
    OverlayRow(icon = icon, title = title, onClick = onClick) {
        Switch(checked = on, onCheckedChange = { onClick() }, colors = colors)
    }
}

@Composable
private fun OverlayChevronRow(icon: ImageVector, title: String, onClick: () -> Unit) {
    OverlayRow(icon = icon, title = title, onClick = onClick) {
        Icon(Icons.Outlined.ChevronRight, contentDescription = null, tint = Color.White.copy(alpha = 0.45f), modifier = Modifier.size(18.dp))
    }
}

@Composable
private fun OverlayCheckRow(label: String, on: Boolean, onChange: (Boolean) -> Unit) {
    OverlayRow(
        icon = if (on) Icons.Outlined.CheckBox else Icons.Outlined.CheckBoxOutlineBlank,
        title = label,
        onClick = { onChange(!on) },
    )
}

@Composable
private fun TextChoice(label: String, on: Boolean, accent: Color, onClick: () -> Unit) {
    Text(
        label,
        color = if (on) accent else Color.White.copy(alpha = 0.78f),
        fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal,
        fontSize = 14.sp,
        maxLines = 1,
        modifier = Modifier.clickable(onClick = onClick),
    )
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
    val bar = Modifier.then(if (showTimes) Modifier.weight(1f).padding(horizontal = 8.dp) else Modifier.fillMaxWidth())
    if (!showTimes) {
        Slider(
            value = if (duration > 0) position.coerceIn(0, duration).toFloat() else 0f,
            onValueChange = { onSeek(it.toLong()) },
            valueRange = 0f..max(1L, duration).toFloat(),
            enabled = duration > 0,
            colors = sliderColors,
            modifier = Modifier.fillMaxWidth(),
        )
        return
    }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(
            formatPlayerTime(position),
            color = color,
            fontSize = 12.sp,
            modifier = Modifier.widthIn(min = 40.dp),
        )
        Slider(
            value = if (duration > 0) position.coerceIn(0, duration).toFloat() else 0f,
            onValueChange = { onSeek(it.toLong()) },
            valueRange = 0f..max(1L, duration).toFloat(),
            enabled = duration > 0,
            colors = sliderColors,
            modifier = bar,
        )
        Text(
            formatPlayerTime(duration),
            color = color,
            fontSize = 12.sp,
            modifier = Modifier.widthIn(min = 40.dp),
            textAlign = TextAlign.End,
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
