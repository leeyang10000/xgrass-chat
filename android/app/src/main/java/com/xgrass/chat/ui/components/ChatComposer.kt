@file:OptIn(ExperimentalFoundationApi::class)

package com.xgrass.chat.ui.components

import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.ArrowUpward
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Mic
import androidx.compose.material.icons.outlined.Stop
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.asPaddingValues
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.ChatController
import com.xgrass.chat.data.PendingAttachment
import com.xgrass.chat.data.PreviewSource
import com.xgrass.chat.domain.ChatState
import com.xgrass.chat.ui.ComposerAction
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.PreviewRequest
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.XType
import com.xgrass.chat.ui.composerAction
import com.xgrass.chat.ui.composerSendEnabled

@Composable
fun ChatComposer(
    chat: ChatState,
    container: AppContainer,
    speechAvailable: Boolean,
    onPickFiles: () -> Unit,
    onSpeech: () -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    val en = locale == "en"
    val scale = MaterialTheme.typography.bodyMedium.fontSize.value / 14f
    val busySend = container.store.getPref(ChatController.KEY_BUSY_SEND, "queue")
    val canSend = chat.draft.isNotBlank() || chat.draftAttachments.isNotEmpty()
    val running = chat.busy
    val action = composerAction(running, canSend, speechAvailable)
    var inputFocused by remember { mutableStateOf(false) }
    val hasFooterInteraction = true

    val configuration = LocalConfiguration.current
    val density = LocalDensity.current
    val imeBottom = WindowInsets.ime.asPaddingValues().calculateBottomPadding().value
    val availableHeight = (configuration.screenHeightDp - imeBottom - 160f).coerceAtLeast(120f)
    val lineHeightDp = with(density) { (15f * scale * 1.45f).sp.toDp().value }
    val maxLines = UiMetrics.composerMaxLines(availableHeight, lineHeightDp)
    val radius by animateDpAsState(
        if (inputFocused && hasFooterInteraction) UiRadius.lg else UiRadius.xl,
        label = "composerRadius",
    )

    Column(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = UiMetrics.composerInset.dp, vertical = 1.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
            Column(
                Modifier
                    .widthIn(max = UiMetrics.composerMaxWidth.dp)
                    .fillMaxWidth()
                    .shadow(4.dp, RoundedCornerShape(radius), clip = false)
                    .background(c.surface, RoundedCornerShape(radius))
                    .border(
                        if (inputFocused) 1.dp else UiRadius.hairline,
                        if (inputFocused) c.blueBorder else c.borderStrong,
                        RoundedCornerShape(radius),
                    )
                    .padding(UiMetrics.composerInnerPadding.dp),
            ) {
                if (chat.draftAttachments.isNotEmpty()) {
                    ComposerAttachmentTray(
                        attachments = chat.draftAttachments,
                        onRemove = { container.chatController.removeAttachment(it) },
                        onOpen = { file ->
                            val uri = file.uri
                            if (uri != null) {
                                onOpenPreview(
                                    PreviewRequest(PreviewSource.LocalContent(uri, file.name, file.mime.orEmpty())),
                                )
                            }
                        },
                    )
                }
                Row(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(min = UiMetrics.composerInputMinHeight.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    XInlineIconButton(
                        icon = Icons.Outlined.Add,
                        contentDescription = if (en) "Add attachment" else "添加附件",
                        onClick = onPickFiles,
                        visualSize = UiMetrics.composerKey.dp,
                        iconSize = UiMetrics.composerAddIcon.dp,
                        tint = c.secondary,
                        touchSize = 48.dp,
                    )
                    BasicTextField(
                        value = chat.draft,
                        onValueChange = { container.chatController.updateDraft(it) },
                        modifier = Modifier
                            .weight(1f)
                            .heightIn(min = 36.dp)
                            .onFocusChanged { inputFocused = it.isFocused },
                        textStyle = XType.base(15f * scale, 1.45f).copy(color = c.text),
                        cursorBrush = SolidColor(c.blue),
                        maxLines = maxLines,
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Default),
                        decorationBox = { inner ->
                            Box(contentAlignment = Alignment.CenterStart) {
                                if (chat.draft.isEmpty()) {
                                    Text(
                                        if (chat.planModeActive) {
                                            if (en) "Describe the plan, or the task to complete…" else "描述计划，或输入要完成的任务…"
                                        } else {
                                            if (en) "What can I help with…" else "有什么可以帮忙的…"
                                        },
                                        color = c.caption,
                                        style = XType.base(15f * scale, 1.45f),
                                        maxLines = 2,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                                inner()
                            }
                        },
                    )
                    Spacer(Modifier.width(UiMetrics.composerKeyGap.dp))
                    ComposerPrimaryAction(
                        action = action,
                        canSend = canSend,
                        submitting = chat.submitting,
                        onStop = { container.chatController.abort() },
                        onVoice = onSpeech,
                        onSend = { container.chatController.sendCurrentDraft() },
                        en = en,
                    )
                }
                // Compact footer: plan / compact pills + busy-send hint.
                Row(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(min = 44.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    XComposerPill(
                        label = if (chat.planModeActive) {
                            if (en) "Plan ✓" else "计划 ✓"
                        } else {
                            if (en) "Plan" else "/计划"
                        },
                        active = chat.planModeActive,
                        enabled = true,
                        onClick = { container.chatController.setMode(!chat.planModeActive) },
                    )
                    Spacer(Modifier.width(6.dp))
                    XComposerPill(
                        label = if (en) "Compact" else "压缩",
                        active = false,
                        enabled = !running,
                        onClick = { container.chatController.compact() },
                    )
                    if (running) {
                        Spacer(Modifier.width(8.dp))
                        Text(
                            if (busySend == "now") {
                                if (en) "Sends immediately as a steer" else "发送将立即插话到当前运行"
                            } else {
                                if (en) "Queues, sends after reply" else "发送将排队，当前回复结束后自动发出"
                            },
                            color = c.tertiary,
                            style = XType.micro(),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun ComposerPrimaryAction(
    action: ComposerAction,
    canSend: Boolean,
    submitting: Boolean,
    onStop: () -> Unit,
    onVoice: () -> Unit,
    onSend: () -> Unit,
    en: Boolean,
) {
    val c = LocalXColors.current
    val visual = UiMetrics.composerKey.dp
    when (action) {
        ComposerAction.Stop -> Box(
            Modifier
                .size(48.dp)
                .clip(CircleShape)
                .clickable(role = Role.Button, onClick = onStop)
                .semantics { contentDescription = if (en) "Stop" else "停止" },
            contentAlignment = Alignment.Center,
        ) {
            Box(
                Modifier
                    .size(visual)
                    .shadow(1.dp, CircleShape, clip = false)
                    .background(c.text, CircleShape),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Outlined.Stop, contentDescription = null, tint = c.bg, modifier = Modifier.size(16.dp))
            }
        }
        ComposerAction.Voice -> XInlineIconButton(
            icon = Icons.Outlined.Mic,
            contentDescription = if (en) "Voice input" else "语音输入",
            onClick = onVoice,
            visualSize = visual,
            iconSize = 20.dp,
            tint = c.secondary,
            touchSize = 48.dp,
        )
        ComposerAction.Send -> {
            val enabled = composerSendEnabled(canSend, submitting)
            Box(
                Modifier
                    .size(48.dp)
                    .clip(CircleShape)
                    .clickable(enabled = enabled, role = Role.Button, onClick = onSend)
                    .semantics { contentDescription = if (en) "Send" else "发送" },
                contentAlignment = Alignment.Center,
            ) {
                Box(
                    Modifier
                        .size(visual)
                        .shadow(if (enabled) 1.dp else 0.dp, CircleShape, clip = false)
                        .background(if (enabled) c.text else c.surfaceStrong, CircleShape)
                        .border(UiRadius.hairline, if (enabled) Color.Transparent else c.border, CircleShape),
                    contentAlignment = Alignment.Center,
                ) {
                    if (submitting) {
                        CircularProgressIndicator(
                            modifier = Modifier.size(16.dp),
                            strokeWidth = 2.dp,
                            color = c.caption,
                        )
                    } else {
                        Icon(
                            Icons.Outlined.ArrowUpward,
                            contentDescription = null,
                            tint = if (enabled) c.bg else c.caption,
                            modifier = Modifier.size(18.dp),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun XComposerPill(
    label: String,
    active: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(14.dp)
    Box(
        Modifier
            .heightIn(min = 40.dp)
            .clip(shape)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = 2.dp),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier
                .height(28.dp)
                .background(
                    if (active) c.blueSoft else c.bgSoft,
                    shape,
                )
                .border(
                    UiRadius.hairline,
                    if (active) c.blueBorder else c.border,
                    shape,
                )
                .padding(horizontal = 10.dp),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                label,
                color = when {
                    !enabled -> c.caption
                    active -> c.blue
                    else -> c.secondary
                },
                style = XType.micro(),
            )
        }
    }
}

@Composable
private fun ComposerAttachmentTray(
    attachments: List<PendingAttachment>,
    onRemove: (Int) -> Unit,
    onOpen: (PendingAttachment) -> Unit,
) {
    val c = LocalXColors.current
    Row(
        Modifier
            .fillMaxWidth()
            .height(UiMetrics.composerAttachmentHeight.dp)
            .horizontalScroll(rememberScrollState()),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        attachments.forEachIndexed { index, file ->
            Row(
                Modifier
                    .padding(end = 6.dp)
                    .height(48.dp)
                    .background(c.bgSoft, RoundedCornerShape(UiRadius.sm))
                    .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.sm)),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Row(
                    Modifier
                        .height(48.dp)
                        .clickable { onOpen(file) }
                        .padding(start = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.widthIn(max = 140.dp)) {
                        Text(
                            file.name.ifBlank { "附件" },
                            color = c.text,
                            style = XType.caption(),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            formatSize(file.bytes.size.toLong()),
                            color = c.tertiary,
                            style = XType.micro(),
                            maxLines = 1,
                        )
                    }
                }
                XInlineIconButton(
                    icon = Icons.Outlined.Close,
                    contentDescription = "移除附件",
                    onClick = { onRemove(index) },
                    visualSize = 24.dp,
                    iconSize = 14.dp,
                    tint = c.tertiary,
                    touchSize = 48.dp,
                )
            }
        }
    }
}

@Composable
fun ContextIndicator(percent: Int, en: Boolean, modifier: Modifier = Modifier) {
    val c = LocalXColors.current
    val safe = percent.coerceIn(0, 100)
    Row(
        modifier,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Canvas(Modifier.size(15.dp)) {
            val stroke = 1.6.dp.toPx()
            val inset = stroke / 2f
            val arcSize = Size(size.width - stroke, size.height - stroke)
            drawArc(
                color = c.border,
                startAngle = -90f,
                sweepAngle = 360f,
                useCenter = false,
                topLeft = androidx.compose.ui.geometry.Offset(inset, inset),
                size = arcSize,
                style = Stroke(width = stroke),
            )
            if (safe > 0) {
                drawArc(
                    color = if (safe >= 90) c.red else c.blue,
                    startAngle = -90f,
                    sweepAngle = 360f * safe / 100f,
                    useCenter = false,
                    topLeft = androidx.compose.ui.geometry.Offset(inset, inset),
                    size = arcSize,
                    style = Stroke(width = stroke, cap = StrokeCap.Round),
                )
            }
        }
        Spacer(Modifier.width(6.dp))
        Text(
            (if (en) "Context · $safe%" else "上下文 · $safe%"),
            color = c.tertiary,
            fontSize = 12.sp,
            lineHeight = 16.sp,
        )
    }
}
