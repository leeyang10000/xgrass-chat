package com.xgrass.chat.cua

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.os.Build
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.io.ByteArrayOutputStream
import kotlin.coroutines.coroutineContext

/**
 * Local read-only preview quality presets. Portrait defaults follow the plan
 * (360x800 SD / 540x1200 HD); landscape swaps width and height.
 */
enum class PreviewQuality(val width: Int, val height: Int) {
    SD(360, 800),
    HD(540, 1200),
}

data class PreviewFrame(
    val bytes: ByteArray,
    val width: Int,
    val height: Int,
)

/**
 * UI-only preview state. It is never serialized to Rust, never enters a model
 * message or action result, and is cleared on task end, revocation, pause,
 * sensitive UI, rotation/window change, or losing overlay/app visibility.
 */
data class ControlPreviewState(
    val enabled: Boolean = true,
    val inAppVisible: Boolean = false,
    val overlayVisible: Boolean = false,
    val quality: PreviewQuality = PreviewQuality.SD,
    val frame: PreviewFrame? = null,
    val reason: String? = null,
    val taskId: Long? = null,
    val grantEpoch: Long = 0L,
    val windowId: Int = 0,
)

sealed interface PreviewProcessResult {
    data class Ok(val frame: PreviewFrame) : PreviewProcessResult
    data object Black : PreviewProcessResult
    data object TooLarge : PreviewProcessResult
    data object Failed : PreviewProcessResult
}

fun interface PreviewFrameProcessor {
    fun process(frame: WindowFrame, quality: PreviewQuality): PreviewProcessResult
}

/** Pure target-size math shared by the Android processor and JVM tests. */
object PreviewSizing {
    const val MAX_FRAME_BYTES = 128 * 1024
    const val MAX_FPS = 5
    const val FRAME_INTERVAL_MS = 1_000L / MAX_FPS

    fun targetDimensions(sourceWidth: Int, sourceHeight: Int, quality: PreviewQuality): Pair<Int, Int> {
        if (sourceWidth <= 0 || sourceHeight <= 0) return quality.width to quality.height
        val longEdge = maxOf(quality.width, quality.height)
        val shortEdge = minOf(quality.width, quality.height)
        val boxWidth = if (sourceWidth >= sourceHeight) longEdge else shortEdge
        val boxHeight = if (sourceWidth >= sourceHeight) shortEdge else longEdge
        val scale = minOf(
            1f,
            boxWidth.toFloat() / sourceWidth.toFloat(),
            boxHeight.toFloat() / sourceHeight.toFloat(),
        )
        return (sourceWidth * scale).toInt().coerceAtLeast(1) to
            (sourceHeight * scale).toInt().coerceAtLeast(1)
    }
}

/**
 * Android implementation: decode in memory, drop black/protected frames,
 * downscale to the requested preset and re-encode only while <= 128 KiB.
 */
object AndroidPreviewFrameProcessor : PreviewFrameProcessor {
    override fun process(frame: WindowFrame, quality: PreviewQuality): PreviewProcessResult {
        if (frame.bytes.isEmpty()) return PreviewProcessResult.Failed
        val source = runCatching { BitmapFactory.decodeByteArray(frame.bytes, 0, frame.bytes.size) }.getOrNull()
            ?: return PreviewProcessResult.Failed
        try {
            if (isBlack(source)) return PreviewProcessResult.Black
            var targetQuality = quality
            var attempt = 0
            while (true) {
                val (tw, th) = PreviewSizing.targetDimensions(source.width, source.height, targetQuality)
                val scaled = if (tw == source.width && th == source.height) source
                else runCatching { Bitmap.createScaledBitmap(source, tw, th, true) }.getOrNull()
                    ?: return PreviewProcessResult.Failed
                try {
                    val out = ByteArrayOutputStream()
                    if (!scaled.compress(Bitmap.CompressFormat.JPEG, if (attempt == 0) 80 else 62, out)) {
                        return PreviewProcessResult.Failed
                    }
                    val bytes = out.toByteArray()
                    if (bytes.size <= PreviewSizing.MAX_FRAME_BYTES) {
                        return PreviewProcessResult.Ok(PreviewFrame(bytes, scaled.width, scaled.height))
                    }
                } finally {
                    if (scaled !== source) scaled.recycle()
                }
                // HD that is too large degrades to SD, then drops the frame.
                if (attempt == 0 && targetQuality == PreviewQuality.HD) {
                    targetQuality = PreviewQuality.SD
                    attempt += 1
                    continue
                }
                return PreviewProcessResult.TooLarge
            }
        } catch (_: Throwable) {
            return PreviewProcessResult.Failed
        } finally {
            runCatching { source.recycle() }
        }
    }

    private fun isBlack(bitmap: Bitmap): Boolean {
        if (bitmap.width <= 0 || bitmap.height <= 0) return true
        val cols = minOf(bitmap.width, 5)
        val rows = minOf(bitmap.height, 5)
        var maxLuma = 0
        for (r in 0 until rows) {
            val y = ((r + 0.5f) * bitmap.height / rows).toInt().coerceIn(0, bitmap.height - 1)
            for (c in 0 until cols) {
                val x = ((c + 0.5f) * bitmap.width / cols).toInt().coerceIn(0, bitmap.width - 1)
                val pixel = bitmap.getPixel(x, y)
                val luma = (Color.red(pixel) * 299 + Color.green(pixel) * 587 + Color.blue(pixel) * 114) / 1000
                if (luma > maxLuma) maxLuma = luma
            }
        }
        return maxLuma < 6
    }
}

/**
 * Task-bound local preview capture. At most one capture session runs, shared
 * by the in-app preview and the overlay outlet; only the latest frame is held
 * in memory. Frames never pass through the Rust action callback.
 */
class ControlPreviewController(
    private val session: ControlSession,
    private val platform: ControlPlatform,
    private val scope: CoroutineScope,
    private val processor: PreviewFrameProcessor = AndroidPreviewFrameProcessor,
    initialEnabled: Boolean = true,
    private val previewAvailable: () -> Boolean = { Build.VERSION.SDK_INT >= 34 },
    private val onPreferenceChange: (Boolean) -> Unit = {},
    private val captureDispatcher: CoroutineDispatcher = Dispatchers.Default,
    private val backgroundPlatform: () -> ControlPlatform? = { null },
    private val backendRegistry: ControlBackendRegistry? = null,
) {
    private fun platformFor(route: String): ControlPlatform? {
        val normalized = route.ifBlank { ControlProjection.ROUTE_MAIN }
        return if (normalized == ControlProjection.ROUTE_BACKGROUND) backgroundPlatform() else platform
    }

    private fun resolvePlatform(projection: ControlProjection): ControlPlatform? {
        val registry = backendRegistry ?: return platformFor(projection.route)
        return registry.platformFor(projection)
    }

    private fun platformReady(projection: ControlProjection): Boolean {
        return resolvePlatform(projection)?.ready() == true
    }
    private val _state = MutableStateFlow(
        ControlPreviewState(enabled = initialEnabled, quality = PreviewQuality.SD),
    )
    val state: StateFlow<ControlPreviewState> = _state
    private val lock = Any()
    private var loopJob: Job? = null

    init {
        scope.launch {
            session.state.collect { reconcile() }
        }
        scope.launch {
            session.taskProgress.collect { reconcile() }
        }
    }

    fun setEnabled(enabled: Boolean) {
        if (_state.value.enabled == enabled) return
        onPreferenceChange(enabled)
        _state.update { it.copy(enabled = enabled) }
        reconcile()
    }

    fun setQuality(quality: PreviewQuality) {
        if (_state.value.quality == quality) return
        // Old frame may be a different preset; clear before switching.
        _state.update { it.copy(quality = quality, frame = null) }
        reconcile()
    }

    fun setInAppVisible(visible: Boolean) {
        if (_state.value.inAppVisible == visible) return
        _state.update { it.copy(inAppVisible = visible) }
        reconcile()
    }

    fun setOverlayVisible(visible: Boolean) {
        if (_state.value.overlayVisible == visible) return
        _state.update { it.copy(overlayVisible = visible) }
        reconcile()
    }

    /** Clear the image immediately without changing the persisted preference. */
    fun clearFrame(reason: String? = null) {
        _state.update {
            if (it.frame == null && it.reason == reason) it
            else it.copy(frame = null, reason = reason)
        }
    }

    private fun invalidReason(): String? {
        if (!_state.value.enabled) return null
        if (!_state.value.inAppVisible && !_state.value.overlayVisible) return null
        val projection = session.state.value
        val task = session.taskProgress.value
        val owner = session.ownerTaskId()
        return when {
            projection.state == ControlProjection.STATE_PAUSED ->
                if (projection.reason == "sensitive_ui") "sensitive_ui" else "paused"
            projection.state == ControlProjection.STATE_EXPIRED -> "expired"
            !projection.isActive -> "inactive"
            task == null || owner == null -> "task_ended"
            projection.route == ControlProjection.ROUTE_BACKGROUND && resolvePlatform(projection) == null ->
                "route_unavailable"
            !projection.ready || !platformReady(projection) ->
                if (projection.backend == ControlProjection.BACKEND_ACCESSIBILITY) {
                    "accessibility_unavailable"
                } else {
                    "backend_unavailable"
                }
            !previewAvailable() -> "api_unsupported"
            else -> null
        }
    }

    private fun reconcile() {
        val reason = invalidReason()
        val canCapture = _state.value.enabled &&
            (_state.value.inAppVisible || _state.value.overlayVisible) &&
            reason == null
        if (!canCapture) {
            synchronized(lock) {
                loopJob?.cancel()
                loopJob = null
            }
            _state.update { current ->
                val nextTask = session.taskProgress.value
                val projection = session.state.value
                current.copy(
                    frame = null,
                    reason = reason,
                    taskId = if (reason == null) current.taskId else nextTask?.let { session.ownerTaskId() },
                    grantEpoch = if (reason == null) current.grantEpoch else projection.grantEpoch,
                )
            }
            return
        }
        val snapshot = _state.value
        if (snapshot.taskId != session.ownerTaskId() || snapshot.grantEpoch != session.state.value.grantEpoch) {
            // Task instance or grant changed: old frame must never flash.
            _state.update { it.copy(frame = null, reason = null) }
        }
        synchronized(lock) {
            if (loopJob?.isActive == true) return
            loopJob = scope.launch(captureDispatcher) { captureLoop() }
        }
    }

    private suspend fun captureLoop() {
        var lastOrientation: Boolean? = null
        val captureJob = coroutineContext[Job]
        while (captureJob?.isActive == true) {
            val projection = session.tick()
            val task = session.taskProgress.value
            val owner = session.ownerTaskId()
            val current = _state.value
            val visible = current.enabled && (current.inAppVisible || current.overlayVisible)
            val capturePlatform = resolvePlatform(projection)
            if (!visible || !projection.isActive || task == null || owner == null ||
                capturePlatform == null || !projection.ready || !capturePlatform.ready() || !previewAvailable()
            ) {
                reconcile()
                return
            }
            val identity = capturePlatform.foregroundIdentity()
            if (identity == null || identity.packageName != task.packageName ||
                !ControlPolicy.allows(projection, identity.packageName)
            ) {
                clearFrame("target_lost")
                delay(PreviewSizing.FRAME_INTERVAL_MS)
                continue
            }
            val grantEpoch = projection.grantEpoch
            val surfaceEpoch = projection.surfaceEpoch
            val windowId = identity.windowId
            val frame = runCatching {
                capturePlatform.takeWindowFrame(windowId) {
                    val outlet = _state.value
                    captureJob?.isActive != true ||
                        !outlet.enabled || !(outlet.inAppVisible || outlet.overlayVisible) ||
                        outlet.quality != current.quality ||
                        session.state.value.grantEpoch != grantEpoch ||
                        session.ownerTaskId() != owner || session.state.value.state != ControlProjection.STATE_ACTIVE
                }
            }.getOrNull()
            // Re-check task, grant, route, screen epoch, outlet visibility,
            // quality and foreground identity after the capture before exposing
            // any pixels. A hidden/replaced outlet must never receive a late frame.
            val after = session.tick()
            val afterTask = session.taskProgress.value
            val afterState = _state.value
            val afterIdentity = capturePlatform.foregroundIdentity()
            if (!afterState.enabled || !(afterState.inAppVisible || afterState.overlayVisible) ||
                afterState.quality != current.quality ||
                !after.isActive || after.grantEpoch != grantEpoch ||
                after.surfaceEpoch != surfaceEpoch || after.route != projection.route ||
                session.ownerTaskId() != owner || afterTask?.packageName != task.packageName ||
                afterIdentity != identity
            ) {
                if (!afterState.enabled || !(afterState.inAppVisible || afterState.overlayVisible)) {
                    clearFrame(null)
                } else {
                    clearFrame("target_lost")
                }
                delay(PreviewSizing.FRAME_INTERVAL_MS)
                continue
            }
            if (frame == null) {
                clearFrame("capture_failed")
                delay(PreviewSizing.FRAME_INTERVAL_MS)
                continue
            }
            val orientation = frame.width >= frame.height
            if (lastOrientation != null && lastOrientation != orientation) {
                // Rotation: clear the old orientation before accepting the new frame.
                clearFrame("rotated")
            }
            lastOrientation = orientation
            when (val processed = runCatching { processor.process(frame, current.quality) }
                .getOrElse { PreviewProcessResult.Failed }) {
                is PreviewProcessResult.Ok -> _state.update {
                    it.copy(
                        frame = processed.frame,
                        reason = null,
                        taskId = owner,
                        grantEpoch = grantEpoch,
                        windowId = windowId,
                    )
                }
                PreviewProcessResult.Black -> clearFrame("black_frame")
                PreviewProcessResult.TooLarge -> clearFrame("frame_too_large")
                PreviewProcessResult.Failed -> clearFrame("capture_failed")
            }
            delay(PreviewSizing.FRAME_INTERVAL_MS)
        }
    }
}
