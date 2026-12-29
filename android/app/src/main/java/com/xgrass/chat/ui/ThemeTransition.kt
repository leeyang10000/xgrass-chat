package com.xgrass.chat.ui

import android.animation.ValueAnimator
import android.graphics.Bitmap
import android.graphics.Rect
import android.os.Handler
import android.os.Looper
import android.view.PixelCopy
import android.view.View
import android.view.Window
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.xgrass.chat.data.AppearanceDefaults
import com.xgrass.chat.data.AppearanceState
import com.xgrass.chat.data.PaletteId
import java.util.LinkedHashMap
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.roundToInt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private const val REVEAL_DURATION_MS = 450
private const val SCREENSHOT_TIMEOUT_MS = 100L
private const val LOOK_MATCH_TIMEOUT_MS = 250L

/** The actual resolved colors shown by the root theme. */
data class Look(val dark: Boolean, val palette: PaletteId)

fun resolveDark(theme: String, systemDark: Boolean): Boolean = when (theme) {
    "dark" -> true
    "light" -> false
    else -> systemDark
}

fun lookOf(state: AppearanceState, systemDark: Boolean): Look =
    Look(resolveDark(state.theme, systemDark), state.palette)

data class RevealPoint(val x: Float, val y: Float)

data class RevealSize(val width: Float, val height: Float)

data class HostBounds(val origin: RevealPoint, val size: RevealSize) {
    val usable: Boolean get() = size.width > 0f && size.height > 0f
}

fun applyAppearanceField(state: AppearanceState, field: String, value: Any): AppearanceState = when (field) {
    "theme" -> state.copy(theme = value.toString())
    "palette" -> state.copy(
        palette = if (value is PaletteId) value else PaletteId.fromWire(value.toString()),
    )
    "locale" -> state.copy(locale = value.toString())
    "fontSize" -> state.copy(
        fontSize = value.toString().toIntOrNull()?.coerceIn(12, 20) ?: state.fontSize,
    )
    "chatFontSize" -> state.copy(
        chatFontSize = AppearanceDefaults.normalizeChatFontSize(value.toString().toIntOrNull()),
    )
    else -> state
}

private fun appearanceFieldValue(state: AppearanceState, field: String): Any? = when (field) {
    "theme" -> state.theme
    "palette" -> state.palette.wire
    "locale" -> state.locale
    "fontSize" -> state.fontSize
    "chatFontSize" -> state.chatFontSize
    else -> null
}

fun effectiveAppearance(committed: AppearanceState, pending: Map<String, Any>): AppearanceState {
    var state = committed
    for ((field, value) in pending) state = applyAppearanceField(state, field, value)
    return state
}

enum class SelectionAction { Ignore, PreferenceOnly, ApplyDirect, Reveal }

data class SelectionDecision(
    val action: SelectionAction,
    val targetLook: Look? = null,
    val nextState: AppearanceState,
)

/**
 * Decides one appearance selection against the latest committed state plus any
 * pending selections. Duplicate selections are ignored only when the effective
 * value is already selected; a pending conflicting value is still a real change.
 */
fun decideSelection(
    committed: AppearanceState,
    pending: Map<String, Any>,
    field: String,
    value: Any,
    systemDark: Boolean,
    canAnimate: Boolean,
): SelectionDecision {
    val effective = effectiveAppearance(committed, pending)
    val current = appearanceFieldValue(effective, field)
    val valueText = if (field == "palette" && value is PaletteId) value.wire else value.toString()
    if (current != null && current.toString() == valueText) {
        return SelectionDecision(SelectionAction.Ignore, nextState = effective)
    }
    val oldLook = lookOf(effective, systemDark)
    val next = applyAppearanceField(effective, field, value)
    val newLook = lookOf(next, systemDark)
    val visualField = field == "theme" || field == "palette"
    val action = when {
        !visualField || oldLook == newLook -> SelectionAction.PreferenceOnly
        canAnimate -> SelectionAction.Reveal
        else -> SelectionAction.ApplyDirect
    }
    return SelectionDecision(
        action = action,
        targetLook = if (action == SelectionAction.Reveal) newLook else null,
        nextState = next,
    )
}

fun mergePendingSelection(
    pending: Map<String, Any>,
    field: String,
    value: Any,
): LinkedHashMap<String, Any> {
    val next = LinkedHashMap(pending)
    next.remove(field)
    next[field] = value
    return next
}

fun farthestCornerRadius(x: Float, y: Float, width: Float, height: Float): Float {
    val dx = max(x, width - x)
    val dy = max(y, height - y)
    return hypot(dx.toDouble(), dy.toDouble()).toFloat()
}

fun hostLocalOrigin(
    controlCenterInWindow: RevealPoint?,
    hostOriginInWindow: RevealPoint,
    hostSize: RevealSize,
): RevealPoint {
    if (hostSize.width <= 0f || hostSize.height <= 0f) return RevealPoint(0f, 0f)
    if (controlCenterInWindow == null) {
        return RevealPoint(hostSize.width / 2f, hostSize.height / 2f)
    }
    return RevealPoint(
        (controlCenterInWindow.x - hostOriginInWindow.x).coerceIn(0f, hostSize.width),
        (controlCenterInWindow.y - hostOriginInWindow.y).coerceIn(0f, hostSize.height),
    )
}

fun normalizeHostBounds(bounds: HostBounds): HostBounds = HostBounds(
    origin = RevealPoint(bounds.origin.x.roundToInt().toFloat(), bounds.origin.y.roundToInt().toFloat()),
    size = RevealSize(
        bounds.size.width.roundToInt().toFloat().coerceAtLeast(0f),
        bounds.size.height.roundToInt().toFloat().coerceAtLeast(0f),
    ),
)

/**
 * Pure id bookkeeping for capture/overlay requests. Only one physical capture
 * may be in flight, and a late callback or an old overlay cleanup can never
 * affect a newer request.
 */
class RevealRequestTracker {
    private var nextId = 0L

    var captureId: Long? = null
        private set

    var overlayId: Long? = null
        private set

    var physicalCaptureId: Long? = null
        private set

    fun startCapture(): Long? {
        if (captureId != null || physicalCaptureId != null) return null
        val id = ++nextId
        captureId = id
        physicalCaptureId = id
        return id
    }

    fun cancelCapture() {
        captureId = null
    }

    /** Releases the physical capture slot. Returns true only for the active request. */
    fun onCaptureCallback(id: Long): Boolean {
        if (physicalCaptureId == id) physicalCaptureId = null
        return captureId == id
    }

    /** Invalidates the logical request but keeps the physical slot until its callback arrives. */
    fun timeoutCapture(id: Long): Boolean {
        if (captureId != id) return false
        captureId = null
        return true
    }

    fun publishOverlay(id: Long): Boolean {
        if (captureId != id) return false
        captureId = null
        overlayId = id
        return true
    }

    /** Clears the overlay only if it is still the given request. */
    fun finishOverlay(id: Long): Boolean {
        if (overlayId != id) return false
        overlayId = null
        return true
    }
}

internal data class ThemeRevealOverlay(
    val id: Long,
    val bitmap: Bitmap,
    val origin: RevealPoint,
    val target: Look,
    val committed: Boolean,
    val animate: Boolean,
)

internal val LocalThemeRevealController = staticCompositionLocalOf<ThemeRevealController> {
    error("ThemeRevealHost is not available")
}

internal class ThemeRevealController {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    private class PendingSelection(
        val field: String,
        val value: Any,
        val originWindow: RevealPoint?,
        var allowReveal: Boolean,
        val write: suspend () -> String?,
        val reportError: (String) -> Unit,
    )

    private data class CaptureState(
        val id: Long,
        val target: Look,
        val origin: RevealPoint,
        val bounds: HostBounds,
        val window: Window,
        val view: View,
    )

    var overlay by mutableStateOf<ThemeRevealOverlay?>(null)
        private set

    private val tracker = RevealRequestTracker()
    private var committed = AppearanceState()
    private var systemDark = false
    private var window: Window? = null
    private var hostView: View? = null
    private var hostBounds: HostBounds? = null

    private val queued = LinkedHashMap<String, PendingSelection>()
    private val batch = mutableListOf<PendingSelection>()
    private var currentWrite: PendingSelection? = null
    private var writing = false
    private var captureState: CaptureState? = null
    private var captureTimeoutJob: Job? = null
    private var lookMatchJob: Job? = null
    private var startedOverlayId: Long? = null

    fun syncCommitted(state: AppearanceState) {
        committed = state
    }

    fun syncSystemDark(dark: Boolean) {
        systemDark = dark
    }

    fun attach(window: Window?, view: View) {
        this.window = window
        this.hostView = view
    }

    fun detach() {
        cancelVisual(flushPending = true)
        window = null
        hostView = null
        hostBounds = null
    }

    fun updateHostBounds(bounds: HostBounds) {
        val next = normalizeHostBounds(bounds)
        val previous = hostBounds
        if (previous == next) return
        hostBounds = next
        if (previous != null) cancelVisual(flushPending = true)
    }

    fun onAppearancePageLeft() {
        cancelVisual(flushPending = true)
    }

    fun onHostStopped() {
        cancelVisual(flushPending = true)
    }

    fun select(
        field: String,
        value: Any,
        originWindow: RevealPoint?,
        systemDark: Boolean,
        write: suspend () -> String?,
        reportError: (String) -> Unit,
    ) {
        this.systemDark = systemDark
        val decision = decideSelection(
            committed = committed,
            pending = pendingValues(),
            field = field,
            value = value,
            systemDark = systemDark,
            canAnimate = ValueAnimator.areAnimatorsEnabled(),
        )
        if (decision.action == SelectionAction.Ignore) return
        val allowReveal = decision.action == SelectionAction.Reveal
        val selection = PendingSelection(field, value, originWindow, allowReveal, write, reportError)

        if (writing) {
            queued.remove(field)
            queued[field] = selection
            if (allowReveal) freezeOverlay() else removeOverlayInternal()
            return
        }

        if (tracker.captureId != null) {
            // A new click invalidates the in-flight screenshot. Commit all
            // pending fields and this selection immediately, without animation.
            tracker.cancelCapture()
            captureState = null
            captureTimeoutJob?.cancel()
            captureTimeoutJob = null
            for (entry in queued.values) entry.allowReveal = false
            selection.allowReveal = false
            queued.remove(field)
            queued[field] = selection
            removeOverlayInternal()
            schedule()
            return
        }

        queued.remove(field)
        queued[field] = selection
        if (!allowReveal) removeOverlayInternal()
        schedule()
    }

    fun onAnimationStarted(id: Long) {
        if (overlay?.id != id) return
        startedOverlayId = id
        lookMatchJob?.cancel()
        lookMatchJob = null
    }

    fun onAnimationFinished(id: Long) {
        removeOverlay(id)
    }

    fun onLookMismatch(id: Long) {
        removeOverlay(id)
    }

    private fun pendingValues(): Map<String, Any> {
        val values = LinkedHashMap<String, Any>()
        currentWrite?.let { values[it.field] = it.value }
        for (entry in batch) values[entry.field] = entry.value
        for ((field, entry) in queued) values[field] = entry.value
        return values
    }

    private fun freezeOverlay() {
        val current = overlay ?: return
        if (current.animate) overlay = current.copy(animate = false)
    }

    private fun removeOverlayInternal() {
        lookMatchJob?.cancel()
        lookMatchJob = null
        val current = overlay ?: return
        tracker.finishOverlay(current.id)
        overlay = null
        startedOverlayId = null
    }

    private fun removeOverlay(id: Long): Boolean {
        if (overlay?.id != id) return false
        lookMatchJob?.cancel()
        lookMatchJob = null
        tracker.finishOverlay(id)
        overlay = null
        if (startedOverlayId == id) startedOverlayId = null
        return true
    }

    private fun takeAllQueued(): List<PendingSelection> {
        val entries = queued.values.toList()
        queued.clear()
        return entries
    }

    private fun schedule() {
        if (writing) return
        if (queued.isEmpty()) return
        if (tracker.captureId != null) return

        val leadingDirect = mutableListOf<PendingSelection>()
        for (entry in queued.values) {
            if (entry.allowReveal) break
            leadingDirect.add(entry)
        }
        if (leadingDirect.isNotEmpty()) {
            for (entry in leadingDirect) queued.remove(entry.field)
            removeOverlayInternal()
            startWriteBatch(leadingDirect, overlayId = null)
            return
        }

        val beforeLook = lookOf(committed, systemDark)
        val afterLook = lookOf(effectiveAppearance(committed, pendingValues()), systemDark)
        val visualChange = beforeLook != afterLook

        if (!visualChange || !ValueAnimator.areAnimatorsEnabled() || !hostReadyForCapture()) {
            val entries = takeAllQueued()
            removeOverlayInternal()
            startWriteBatch(entries, overlayId = null)
            return
        }

        val bounds = hostBounds ?: return
        val captureWindow = window ?: return
        val captureView = hostView ?: return
        val id = tracker.startCapture()
        if (id == null) {
            val entries = takeAllQueued()
            removeOverlayInternal()
            startWriteBatch(entries, overlayId = null)
            return
        }
        val first = queued.values.first()
        val origin = hostLocalOrigin(first.originWindow, bounds.origin, bounds.size)
        val capture = CaptureState(id, afterLook, origin, bounds, captureWindow, captureView)
        captureState = capture
        freezeOverlay()
        performCapture(capture)
    }

    private fun sourceRect(bounds: HostBounds): Rect {
        val left = bounds.origin.x.roundToInt()
        val top = bounds.origin.y.roundToInt()
        val width = bounds.size.width.roundToInt().coerceAtLeast(0)
        val height = bounds.size.height.roundToInt().coerceAtLeast(0)
        return Rect(left, top, left + width, top + height)
    }

    private fun isValidSourceRect(rect: Rect, window: Window): Boolean {
        if (rect.width() <= 0 || rect.height() <= 0) return false
        if (rect.left < 0 || rect.top < 0) return false
        val decor = window.decorView
        if (!decor.isAttachedToWindow) return false
        if (decor.width <= 0 || decor.height <= 0) return false
        return rect.right <= decor.width && rect.bottom <= decor.height
    }

    private fun hostReadyForCapture(): Boolean {
        val w = window ?: return false
        val v = hostView ?: return false
        val b = hostBounds ?: return false
        if (!v.isAttachedToWindow) return false
        if (!b.usable) return false
        return isValidSourceRect(sourceRect(b), w)
    }

    private fun captureStillValid(capture: CaptureState): Boolean {
        val w = window ?: return false
        val v = hostView ?: return false
        val b = hostBounds ?: return false
        if (w !== capture.window || v !== capture.view) return false
        if (!v.isAttachedToWindow) return false
        if (b != capture.bounds) return false
        if (!b.usable) return false
        if (!isValidSourceRect(sourceRect(b), w)) return false
        return tracker.captureId == capture.id
    }

    private fun performCapture(capture: CaptureState) {
        val rect = sourceRect(capture.bounds)
        val width = rect.width()
        val height = rect.height()
        val bitmap = try {
            Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        } catch (_: Throwable) {
            null
        }
        if (bitmap == null) {
            failCapture(capture.id)
            return
        }
        captureTimeoutJob?.cancel()
        captureTimeoutJob = scope.launch {
            delay(SCREENSHOT_TIMEOUT_MS)
            if (captureState?.id == capture.id && tracker.timeoutCapture(capture.id)) {
                captureState = null
                captureTimeoutJob = null
                drainAfterCaptureFailure()
            }
        }
        try {
            PixelCopy.request(
                capture.window,
                rect,
                bitmap,
                { result -> onCaptureCallback(capture.id, result, bitmap) },
                Handler(Looper.getMainLooper()),
            )
        } catch (_: Throwable) {
            captureTimeoutJob?.cancel()
            captureTimeoutJob = null
            tracker.onCaptureCallback(capture.id)
            failCapture(capture.id)
        }
    }

    private fun failCapture(id: Long) {
        if (tracker.captureId != id) return
        tracker.cancelCapture()
        captureState = null
        captureTimeoutJob?.cancel()
        captureTimeoutJob = null
        drainAfterCaptureFailure()
    }

    private fun drainAfterCaptureFailure() {
        removeOverlayInternal()
        for (entry in queued.values) entry.allowReveal = false
        if (!writing) schedule()
    }

    private fun onCaptureCallback(id: Long, result: Int, bitmap: Bitmap) {
        val accepted = tracker.onCaptureCallback(id)
        if (!accepted) return
        if (captureState?.id == id) {
            captureTimeoutJob?.cancel()
            captureTimeoutJob = null
        }
        if (result != PixelCopy.SUCCESS) {
            failCapture(id)
            return
        }
        val capture = captureState
        if (capture == null || capture.id != id || !captureStillValid(capture)) {
            failCapture(id)
            return
        }
        if (!tracker.publishOverlay(id)) return
        captureState = null
        lookMatchJob?.cancel()
        lookMatchJob = null
        startedOverlayId = null
        overlay = ThemeRevealOverlay(
            id = id,
            bitmap = bitmap,
            origin = capture.origin,
            target = capture.target,
            committed = false,
            animate = true,
        )
        val entries = takeAllQueued()
        if (entries.isEmpty()) {
            removeOverlay(id)
            return
        }
        startWriteBatch(entries, overlayId = id)
    }

    private fun markOverlayCommitted(id: Long): Boolean {
        val current = overlay ?: return false
        if (current.id != id) return false
        overlay = current.copy(committed = true)
        return true
    }

    private fun startLookMatchTimeout(id: Long) {
        lookMatchJob?.cancel()
        lookMatchJob = scope.launch {
            delay(LOOK_MATCH_TIMEOUT_MS)
            if (overlay?.id == id && startedOverlayId != id) {
                removeOverlay(id)
            }
        }
    }

    private fun startWriteBatch(entries: List<PendingSelection>, overlayId: Long?) {
        if (entries.isEmpty() || writing) return
        writing = true
        batch.clear()
        batch.addAll(entries)
        scope.launch {
            var failed = false
            var canceled = false
            try {
                while (batch.isNotEmpty()) {
                    val entry = batch.removeAt(0)
                    currentWrite = entry
                    val error = try {
                        entry.write()
                    } catch (c: CancellationException) {
                        throw c
                    } catch (t: Throwable) {
                        t.message ?: "保存失败"
                    } finally {
                        currentWrite = null
                    }
                    if (error != null) {
                        failed = true
                        if (overlayId != null) removeOverlay(overlayId)
                        entry.reportError(error)
                    } else {
                        committed = applyAppearanceField(committed, entry.field, entry.value)
                    }
                }
            } catch (c: CancellationException) {
                canceled = true
                throw c
            } finally {
                writing = false
                currentWrite = null
                if (canceled) {
                    batch.clear()
                    if (overlayId != null) removeOverlay(overlayId)
                }
            }
            if (overlayId != null) {
                if (failed) {
                    removeOverlay(overlayId)
                } else if (markOverlayCommitted(overlayId)) {
                    startLookMatchTimeout(overlayId)
                }
            }
            schedule()
        }
    }

    private fun cancelVisual(flushPending: Boolean) {
        if (tracker.captureId != null || captureState != null) {
            tracker.cancelCapture()
            captureState = null
            captureTimeoutJob?.cancel()
            captureTimeoutJob = null
        }
        removeOverlayInternal()
        if (flushPending) {
            for (entry in queued.values) entry.allowReveal = false
            if (!writing) schedule()
        }
    }
}

@Composable
internal fun ThemeRevealHost(
    window: Window?,
    state: AppearanceState,
    systemDark: Boolean,
    look: Look,
    content: @Composable () -> Unit,
) {
    val view = LocalView.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val controller = remember { ThemeRevealController() }

    SideEffect {
        controller.syncSystemDark(systemDark)
        controller.syncCommitted(state)
    }
    DisposableEffect(window, view) {
        controller.attach(window, view)
        onDispose { controller.detach() }
    }
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_STOP) controller.onHostStopped()
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    CompositionLocalProvider(LocalThemeRevealController provides controller) {
        Box(
            Modifier
                .fillMaxSize()
                .onGloballyPositioned { coordinates ->
                    if (coordinates.isAttached) {
                        val position = coordinates.positionInWindow()
                        val size = coordinates.size
                        controller.updateHostBounds(
                            HostBounds(
                                origin = RevealPoint(position.x, position.y),
                                size = RevealSize(size.width.toFloat(), size.height.toFloat()),
                            ),
                        )
                    }
                },
        ) {
            content()
            ThemeRevealLayer(controller, look, Modifier.matchParentSize())
        }
    }
}

@Composable
private fun ThemeRevealLayer(
    controller: ThemeRevealController,
    look: Look,
    modifier: Modifier = Modifier,
) {
    val overlay = controller.overlay ?: return
    val progress = remember(overlay.id) { Animatable(0f) }
    val image = remember(overlay.id) { overlay.bitmap.asImageBitmap() }

    LaunchedEffect(overlay.id, overlay.committed, overlay.animate, look) {
        if (!overlay.committed || !overlay.animate) return@LaunchedEffect
        if (look != overlay.target) {
            controller.onLookMismatch(overlay.id)
            return@LaunchedEffect
        }
        controller.onAnimationStarted(overlay.id)
        progress.animateTo(
            targetValue = 1f,
            animationSpec = tween(
                durationMillis = REVEAL_DURATION_MS,
                easing = CubicBezierEasing(0.42f, 0f, 0.58f, 1f),
            ),
        )
        controller.onAnimationFinished(overlay.id)
    }

    Canvas(
        modifier
            .clearAndSetSemantics {}
            .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen },
    ) {
        drawImage(image)
        val value = progress.value
        if (value > 0f) {
            val radius = value * farthestCornerRadius(
                overlay.origin.x,
                overlay.origin.y,
                size.width,
                size.height,
            )
            drawCircle(
                color = Color.Black,
                radius = radius,
                center = Offset(overlay.origin.x, overlay.origin.y),
                blendMode = BlendMode.Clear,
            )
        }
    }
}
