package com.xgrass.chat.cua

import android.content.Context
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.RectF
import android.graphics.drawable.GradientDrawable
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import com.xgrass.chat.data.AppearanceState
import androidx.compose.ui.graphics.toArgb
import com.xgrass.chat.ui.XColors
import com.xgrass.chat.ui.buildColors
import com.xgrass.chat.ui.resolveDark
import kotlinx.coroutines.flow.StateFlow

/**
 * System overlay for active phone control: a draggable capsule/details card or
 * collapsed ball plus a non-touchable edge glow. It never contains input text,
 * window content or screenshots. When overlay permission is unavailable the
 * caller falls back to the foreground notification and the in-app card.
 *
 * Every stop/pause/resume entry calls the same ControlSession functions; the
 * controller is removed whenever the grant expires/revokes or the task ends.
 */
class ControlOverlayController(
    private val context: Context,
    private val session: ControlSession,
    private val appearance: StateFlow<AppearanceState>,
    private val previewState: StateFlow<ControlPreviewState>,
    private val onPreviewOutletChanged: (Boolean) -> Unit = {},
    private val onOpenChat: () -> Unit,
) {
    private val windowManager = context.getSystemService(Context.WINDOW_SERVICE) as WindowManager
    private val handler = Handler(Looper.getMainLooper())
    private val density = context.resources.displayMetrics.density
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop

    private enum class Mode { CAPSULE, DETAILS, BALL }

    private var mode = Mode.CAPSULE
    private var attached = false
    private var cardView: View? = null
    private var edgeView: EdgeGlowView? = null
    private var cardParams: WindowManager.LayoutParams? = null
    private var edgeParams: WindowManager.LayoutParams? = null
    private var cardX = 12 * density
    private var cardY = 48 * density
    private var lastPaused = false
    private var lastProgress: ControlTaskProgress? = null
    private var lastProjection: ControlProjection? = null
    private var titleView: TextView? = null
    private var detailView: TextView? = null
    private var stepsView: TextView? = null
    private var pauseButton: TextView? = null
    private var previewImage: ImageView? = null
    private var previewStatus: TextView? = null
    private var shownPreviewBytes: ByteArray? = null

    fun isOverlayPermitted(): Boolean = Settings.canDrawOverlays(context)

    /** Idempotent update driven by the service collecting session flows. */
    fun render(projection: ControlProjection, progress: ControlTaskProgress?) {
        val activeGrant = projection.state == ControlProjection.STATE_ACTIVE ||
            projection.state == ControlProjection.STATE_PAUSED
        if (progress == null || !activeGrant || !isOverlayPermitted()) {
            hide()
            return
        }
        lastProjection = projection
        lastProgress = progress
        val paused = projection.state == ControlProjection.STATE_PAUSED
        if (paused && !lastPaused && mode != Mode.BALL) {
            // Sensitive/manual pause expands the takeover card so the holder
            // sees why control stopped without hunting for the capsule.
            mode = Mode.DETAILS
        }
        lastPaused = paused
        ensureAttached()
        updateEdgeGlow(projection, progress)
        rebuildCardIfNeeded()
        updateCardTexts(projection, progress)
        updatePreviewOutlet()
    }

    private fun updatePreviewOutlet() {
        runCatching { onPreviewOutletChanged(attached && mode == Mode.DETAILS) }
    }

    fun hide() {
        handler.removeCallbacksAndMessages(null)
        runCatching { onPreviewOutletChanged(false) }
        cardView?.let { runCatching { windowManager.removeView(it) } }
        edgeView?.let { runCatching { windowManager.removeView(it) } }
        cardView = null
        edgeView = null
        titleView = null
        detailView = null
        stepsView = null
        pauseButton = null
        previewImage = null
        previewStatus = null
        shownPreviewBytes = null
        attached = false
        lastPaused = false
        lastProgress = null
        lastProjection = null
        mode = Mode.CAPSULE
    }

    private fun colors(): XColors {
        val state = appearance.value
        val systemDark = (context.resources.configuration.uiMode and
            android.content.res.Configuration.UI_MODE_NIGHT_MASK) ==
            android.content.res.Configuration.UI_MODE_NIGHT_YES
        return buildColors(resolveDark(state.theme, systemDark), state.palette)
    }

    private fun dp(value: Int): Int = (value * density + 0.5f).toInt()

    private fun rounded(colorInt: Int, strokeColor: Int, radiusDp: Int = 12, strokeDp: Float = 1f): GradientDrawable =
        GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadius = dp(radiusDp).toFloat()
            setColor(colorInt)
            setStroke((strokeDp * density + 0.5f).toInt().coerceAtLeast(1), strokeColor)
        }

    private fun ensureAttached() {
        if (attached) return
        val edge = EdgeGlowView(context)
        val params = WindowManager.LayoutParams(
            WindowManager.LayoutParams.MATCH_PARENT,
            WindowManager.LayoutParams.MATCH_PARENT,
            WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE or
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
                WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
            PixelFormat.TRANSLUCENT,
        ).apply {
            gravity = Gravity.TOP or Gravity.START
        }
        runCatching { windowManager.addView(edge, params) }.onSuccess {
            edgeView = edge
            edgeParams = params
        }
        attached = true
    }

    private fun updateEdgeGlow(projection: ControlProjection, progress: ControlTaskProgress) {
        val edge = edgeView ?: return
        val show = projection.state == ControlProjection.STATE_ACTIVE &&
            progress.phase != ControlTaskProgress.PHASE_PAUSED
        edge.visibility = if (show) View.VISIBLE else View.GONE
        edge.setColor(colors().blue.toArgb())
        edge.invalidate()
    }

    private fun rebuildCardIfNeeded() {
        val existing = cardView
        if (existing != null && existing.tag == mode) return
        if (existing != null) runCatching { windowManager.removeView(existing) }
        cardView = null
        titleView = null
        detailView = null
        stepsView = null
        pauseButton = null
        val c = colors()
        val root = FrameLayout(context)
        root.tag = mode
        val content = when (mode) {
            Mode.CAPSULE -> buildCapsule(c)
            Mode.DETAILS -> buildDetails(c)
            Mode.BALL -> buildBall(c)
        }
        root.addView(content)
        val params = WindowManager.LayoutParams(
            WindowManager.LayoutParams.WRAP_CONTENT,
            WindowManager.LayoutParams.WRAP_CONTENT,
            WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
            PixelFormat.TRANSLUCENT,
        ).apply {
            gravity = Gravity.TOP or Gravity.START
            x = cardX.toInt()
            y = cardY.toInt()
        }
        runCatching { windowManager.addView(root, params) }.onSuccess {
            cardView = root
            cardParams = params
        }
    }

    private fun text(sizeSp: Float, color: Int, bold: Boolean = false): TextView =
        TextView(context).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, sizeSp)
            setTextColor(color)
            if (bold) setTypeface(typeface, android.graphics.Typeface.BOLD)
            includeFontPadding = false
        }

    private fun actionButton(label: String, danger: Boolean = false, primary: Boolean = false): TextView {
        val c = colors()
        val fg = when {
            danger -> c.red.toArgb()
            primary -> c.primaryForeground.toArgb()
            else -> c.blue.toArgb()
        }
        val bg = when {
            danger -> c.red.copy(alpha = 0.12f).toArgb()
            primary -> c.primary.toArgb()
            else -> Color.TRANSPARENT
        }
        return TextView(context).apply {
            text = label
            contentDescription = label
            gravity = Gravity.CENTER
            minHeight = dp(48)
            minWidth = dp(48)
            setPadding(dp(12), dp(8), dp(12), dp(8))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            setTextColor(fg)
            background = if (primary || danger) rounded(bg, if (danger) c.red.toArgb() else c.primary.toArgb(), 8, 0.7f)
            else rounded(Color.TRANSPARENT, c.borderStrong.toArgb(), 8, 0.7f)
            isClickable = true
            isFocusable = true
        }
    }

    private fun buildCapsule(c: XColors): View {
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = dp(48)
            setPadding(dp(12), dp(4), dp(4), dp(4))
            background = rounded(c.surface.copy(alpha = 0.97f).toArgb(), c.borderStrong.toArgb(), 999, 1f)
            elevation = dp(4).toFloat()
            contentDescription = "手机控制胶囊，点击展开详情"
        }
        val title = text(13f, c.text.toArgb(), true).apply {
            maxLines = 1
            ellipsize = android.text.TextUtils.TruncateAt.END
            setPadding(dp(2), dp(8), dp(8), dp(8))
        }
        titleView = title
        row.addView(title, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        val pause = actionButton("暂停")
        pauseButton = pause
        installHoldToStop(pause, shortAction = {
            val current = session.state.value
            if (current.state == ControlProjection.STATE_PAUSED) resumeByHolder() else pauseByHolder()
        })
        row.addView(pause, LinearLayout.LayoutParams(dp(64), dp(48)))
        installDragAndTap(
            row,
            onTap = { mode = Mode.DETAILS; rebuildCardIfNeeded(); lastProjection?.let { p -> lastProgress?.let { t -> render(p, t) } } },
        )
        return row
    }

    private fun buildDetails(c: XColors): View {
        val card = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(14), dp(12), dp(14), dp(10))
            background = rounded(c.surface.toArgb(), c.borderStrong.toArgb(), 12, 1f)
            elevation = dp(6).toFloat()
            minimumWidth = dp(260)
            installDragAndTap(this, onTap = null)
        }
        val title = text(14f, c.text.toArgb(), true)
        titleView = title
        card.addView(title)
        val detail = text(12f, c.secondary.toArgb()).apply {
            setPadding(0, dp(4), 0, 0)
        }
        detailView = detail
        card.addView(detail)
        val previewBox = FrameLayout(context).apply {
            setPadding(0, dp(8), 0, 0)
        }
        val image = ImageView(context).apply {
            contentDescription = "手机控制本机只读预览"
            scaleType = ImageView.ScaleType.FIT_CENTER
            setBackgroundColor(c.bgSoft.toArgb())
            visibility = View.GONE
        }
        previewImage = image
        previewBox.addView(
            image,
            FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, dp(180)),
        )
        val status = text(12f, c.tertiary.toArgb()).apply {
            gravity = Gravity.CENTER
            text = "首帧准备中…"
            minHeight = dp(64)
            setBackgroundColor(c.bgSoft.toArgb())
            setPadding(dp(8), dp(8), dp(8), dp(8))
        }
        previewStatus = status
        previewBox.addView(
            status,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.CENTER,
            ),
        )
        card.addView(
            previewBox,
            LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, dp(180)),
        )
        val steps = text(11f, c.tertiary.toArgb()).apply {
            setPadding(0, dp(4), 0, 0)
        }
        stepsView = steps
        card.addView(steps)
        val row1 = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(8), 0, 0)
        }
        val collapse = actionButton("收起").apply {
            setOnClickListener { mode = Mode.CAPSULE; rebuildAndRender(); updatePreviewOutlet() }
        }
        row1.addView(collapse, LinearLayout.LayoutParams(0, dp(48), 1f))
        val ball = actionButton("收成小球").apply {
            setOnClickListener { mode = Mode.BALL; rebuildAndRender(); updatePreviewOutlet() }
        }
        row1.addView(ball, LinearLayout.LayoutParams(0, dp(48), 1f))
        val contextAction = actionButton("回对话").apply {
            setOnClickListener { onOpenChat() }
        }
        row1.addView(contextAction, LinearLayout.LayoutParams(0, dp(48), 1f))
        card.addView(row1)
        val row2 = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(4), 0, 0)
        }
        val flip = actionButton("换边").apply {
            setOnClickListener { flipSide() }
        }
        row2.addView(flip, LinearLayout.LayoutParams(0, dp(48), 1f))
        val takeover = actionButton("已处理", primary = true).apply {
            tag = "takeover"
            setOnClickListener { resumeByHolder() }
        }
        row2.addView(takeover, LinearLayout.LayoutParams(0, dp(48), 1.4f))
        val stop = actionButton("停止控制", danger = true).apply {
            setOnClickListener { stopByHolder() }
        }
        row2.addView(stop, LinearLayout.LayoutParams(0, dp(48), 1.2f))
        card.addView(row2)
        return card
    }

    private fun buildBall(c: XColors): View {
        val ball = TextView(context).apply {
            text = "控"
            contentDescription = "展开手机控制"
            gravity = Gravity.CENTER
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
            setTextColor(c.primaryForeground.toArgb())
            minWidth = dp(56)
            minHeight = dp(56)
            background = rounded(c.primary.toArgb(), c.borderStrong.toArgb(), 999, 1f)
            elevation = dp(6).toFloat()
        }
        installHoldToStop(ball, shortAction = {
            mode = Mode.DETAILS
            rebuildAndRender()
            updatePreviewOutlet()
        }, dragTarget = ball)
        return ball
    }

    private fun rebuildAndRender() {
        val projection = lastProjection ?: return
        val progress = lastProgress ?: return
        rebuildCardIfNeeded()
        updateCardTexts(projection, progress)
        updateEdgeGlow(projection, progress)
    }

    private fun updateCardTexts(projection: ControlProjection, progress: ControlTaskProgress) {
        val paused = projection.state == ControlProjection.STATE_PAUSED
        val remaining = projection.remainingMs ?: 0L
        val minutes = (remaining / 60_000L).coerceAtLeast(0L)
        val seconds = ((remaining % 60_000L) / 1000L).coerceAtLeast(0L)
        val clock = "%d:%02d".format(minutes, seconds)
        val app = progress.appLabel.ifBlank { progress.packageName.ifBlank { "手机" } }
        val phaseLabel = when {
            paused -> if (progress.phase == ControlTaskProgress.PHASE_PAUSED && projection.reason == "sensitive_ui") "等待接管" else "已暂停"
            progress.phase == ControlTaskProgress.PHASE_ACTING -> "正在操作"
            else -> "正在查看"
        }
        when (mode) {
            Mode.CAPSULE -> {
                titleView?.text = "$app · $phaseLabel"
                pauseButton?.text = if (paused) "继续" else "暂停"
                pauseButton?.contentDescription = if (paused) "继续控制，长按一秒停止" else "暂停控制，长按一秒停止"
            }
            Mode.DETAILS -> {
                titleView?.text = if (paused) "已暂停 · 请你接管 · 剩余 $clock" else "$app · 剩余 $clock"
                detailView?.text = if (paused) {
                    "当前页面需要你在手机上处理。已停止读取和输入，计时继续。"
                } else {
                    "当前：$phaseLabel"
                }
                stepsView?.text = if (progress.steps > 0) "已执行 ${progress.steps} 步" else ""
                stepsView?.visibility = if (progress.steps > 0) View.VISIBLE else View.GONE
                val takeover = cardView?.findViewWithTag<TextView>("takeover")
                takeover?.visibility = if (paused) View.VISIBLE else View.GONE
                updatePreviewInCard()
            }
            Mode.BALL -> {
                // no text updates
            }
        }
    }

    private fun updatePreviewInCard() {
        val image = previewImage ?: return
        val status = previewStatus ?: return
        val preview = previewState.value
        val frame = preview.frame
        if (frame != null) {
            if (shownPreviewBytes !== frame.bytes) {
                val bitmap = runCatching { BitmapFactory.decodeByteArray(frame.bytes, 0, frame.bytes.size) }.getOrNull()
                if (bitmap != null) {
                    image.setImageBitmap(bitmap)
                    shownPreviewBytes = frame.bytes
                } else {
                    image.setImageDrawable(null)
                    shownPreviewBytes = null
                }
            }
            image.visibility = View.VISIBLE
            status.visibility = View.GONE
            return
        }
        image.setImageDrawable(null)
        shownPreviewBytes = null
        image.visibility = View.GONE
        status.visibility = View.VISIBLE
        status.text = when (preview.reason) {
            "sensitive_ui", "paused" -> "已暂停，画面已清除"
            "task_ended", "expired", "inactive" -> "任务已结束，预览已清除"
            "route_unavailable" -> "后台屏预览尚未就绪"
            "api_unsupported" -> "此系统不支持窗口预览"
            "black_frame", "frame_too_large", "capture_failed", "target_lost" -> "预览不可用，正在重试"
            "disabled" -> "本机预览已关闭"
            else -> "首帧准备中…"
        }
    }

    private fun installDragAndTap(view: View, onTap: (() -> Unit)?) {
        var downRawX = 0f
        var downRawY = 0f
        var startX = 0f
        var startY = 0f
        var moved = false
        view.setOnTouchListener { _, event ->
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    downRawX = event.rawX
                    downRawY = event.rawY
                    startX = cardX
                    startY = cardY
                    moved = false
                    true
                }
                MotionEvent.ACTION_MOVE -> {
                    val dx = event.rawX - downRawX
                    val dy = event.rawY - downRawY
                    if (!moved && (kotlin.math.abs(dx) > touchSlop || kotlin.math.abs(dy) > touchSlop)) moved = true
                    if (moved) moveCard(startX + dx, startY + dy)
                    true
                }
                MotionEvent.ACTION_UP -> {
                    if (!moved) onTap?.invoke()
                    true
                }
                MotionEvent.ACTION_CANCEL -> true
                else -> false
            }
        }
    }

    private fun installHoldToStop(view: View, shortAction: () -> Unit, dragTarget: View? = null) {
        var downRawX = 0f
        var downRawY = 0f
        var startX = 0f
        var startY = 0f
        var moved = false
        var held = false
        val stopRunnable = Runnable {
            if (!held) {
                held = true
                stopByHolder()
            }
        }
        // Accessibility services use performClick() instead of raw touch events.
        view.setOnClickListener { shortAction() }
        view.setOnTouchListener { _, event ->
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    downRawX = event.rawX
                    downRawY = event.rawY
                    startX = cardX
                    startY = cardY
                    moved = false
                    held = false
                    view.alpha = 0.8f
                    handler.postDelayed(stopRunnable, HOLD_TO_STOP_MS)
                    true
                }
                MotionEvent.ACTION_MOVE -> {
                    if (dragTarget != null) {
                        val dx = event.rawX - downRawX
                        val dy = event.rawY - downRawY
                        if (!moved && (kotlin.math.abs(dx) > touchSlop || kotlin.math.abs(dy) > touchSlop)) {
                            moved = true
                            handler.removeCallbacks(stopRunnable)
                        }
                        if (moved) moveCard(startX + dx, startY + dy)
                    }
                    true
                }
                MotionEvent.ACTION_UP -> {
                    handler.removeCallbacks(stopRunnable)
                    view.alpha = 1f
                    if (!moved && !held) shortAction()
                    true
                }
                MotionEvent.ACTION_CANCEL -> {
                    handler.removeCallbacks(stopRunnable)
                    view.alpha = 1f
                    true
                }
                else -> false
            }
        }
    }

    private fun moveCard(x: Float, y: Float) {
        val params = cardParams ?: return
        val metrics = context.resources.displayMetrics
        val view = cardView ?: return
        val maxX = (metrics.widthPixels - view.width).coerceAtLeast(0)
        val maxY = (metrics.heightPixels - view.height).coerceAtLeast(0)
        cardX = x.coerceIn(0f, maxX.toFloat())
        cardY = y.coerceIn(0f, maxY.toFloat())
        params.x = cardX.toInt()
        params.y = cardY.toInt()
        runCatching { windowManager.updateViewLayout(view, params) }
    }

    private fun flipSide() {
        val metrics = context.resources.displayMetrics
        val view = cardView ?: return
        val maxX = (metrics.widthPixels - view.width).coerceAtLeast(0).toFloat()
        val target = if (cardX < maxX / 2f) maxX else 0f
        moveCard(target, cardY)
    }

    private fun pauseByHolder() = session.pause("manual_pause")

    private fun resumeByHolder() {
        session.resume(session.ownerTaskId())
    }

    private fun stopByHolder() {
        // Same revocation path as the in-app card and notification action.
        session.revoke("overlay_stop")
    }

    private inner class EdgeGlowView(context: Context) : View(context) {
        private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        private var glowColor = Color.BLUE
        private val rect = RectF()

        fun setColor(color: Int) {
            glowColor = color
        }

        override fun onDraw(canvas: Canvas) {
            super.onDraw(canvas)
            if (visibility != View.VISIBLE) return
            val w = width.toFloat()
            val h = height.toFloat()
            if (w <= 0f || h <= 0f) return
            val edge = dp(3).toFloat()
            val inner = dp(14).toFloat()
            paint.style = Paint.Style.FILL
            paint.color = Color.argb(36, Color.red(glowColor), Color.green(glowColor), Color.blue(glowColor))
            canvas.drawRect(0f, 0f, w, inner, paint)
            canvas.drawRect(0f, h - inner, w, h, paint)
            canvas.drawRect(0f, 0f, inner, h, paint)
            canvas.drawRect(w - inner, 0f, w, h, paint)
            paint.style = Paint.Style.STROKE
            paint.strokeWidth = edge
            paint.color = Color.argb(150, Color.red(glowColor), Color.green(glowColor), Color.blue(glowColor))
            rect.set(edge / 2f, edge / 2f, w - edge / 2f, h - edge / 2f)
            canvas.drawRoundRect(rect, dp(12).toFloat(), dp(12).toFloat(), paint)
        }
    }

    companion object {
        const val HOLD_TO_STOP_MS = 1_000L
    }
}
