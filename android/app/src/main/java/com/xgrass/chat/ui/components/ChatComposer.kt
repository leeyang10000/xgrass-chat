@file:OptIn(ExperimentalFoundationApi::class, ExperimentalLayoutApi::class)

package com.xgrass.chat.ui.components

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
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
import androidx.compose.material.icons.outlined.Compress
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.List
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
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
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current

    val configuration = LocalConfiguration.current
    val density = LocalDensity.current
    val imeBottom = WindowInsets.ime.asPaddingValues().calculateBottomPadding().value
    val availableHeight = (configuration.screenHeightDp - imeBottom - 160f).coerceAtLeast(120f)
    val lineHeightDp = with(density) { (15f * scale * 1.45f).sp.toDp().value }
    val maxLines = UiMetrics.composerMaxLines(availableHeight, lineHeightDp)
    val panelShape = RoundedCornerShape(UiMetrics.composerPanelRadius.dp)

    // Send collapses the keyboard only when the controller accepted the draft.
    // Rejected/empty/duplicate taps leave focus, content and keyboard untouched.
    val send: () -> Unit = {
        if (container.chatController.sendCurrentDraft()) {
            focusManager.clearFocus()
            keyboard?.hide()
        }
    }

    Column(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = UiMetrics.composerInset.dp)
            .padding(top = 1.dp, bottom = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
            Column(
                Modifier
                    .widthIn(max = UiMetrics.composerMaxWidth.dp)
                    .fillMaxWidth()
                    .shadow(4.dp, panelShape, clip = false)
                    .background(c.surface, panelShape)
                    .border(
                        1.5.dp,
                        if (inputFocused) c.blueBorder else c.border,
                        panelShape,
                    )
                    .padding(
                        horizontal = UiMetrics.composerPanelPaddingH.dp,
                        vertical = 0.dp,
                    )
                    .padding(
                        top = UiMetrics.composerPanelPaddingTop.dp,
                        bottom = UiMetrics.composerPanelPaddingBottom.dp,
                    ),
            ) {
                // Attachment row only appears when there is at least one file.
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
                // Full-width editor above the fixed toolbar.
                BasicTextField(
                    value = chat.draft,
                    onValueChange = { container.chatController.updateDraft(it) },
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = UiMetrics.composerInputMinHeight.dp)
                        .onFocusChanged { inputFocused = it.isFocused },
                    textStyle = XType.base(15f * scale, 1.45f).copy(color = c.text),
                    cursorBrush = SolidColor(c.blue),
                    singleLine = false,
                    maxLines = maxLines,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Default),
                    decorationBox = { inner ->
                        Box(
                            Modifier
                                .fillMaxWidth()
                                .heightIn(min = UiMetrics.composerInputMinHeight.dp)
                                .padding(
                                    horizontal = UiMetrics.composerEditorPaddingH.dp,
                                    vertical = UiMetrics.composerEditorPaddingV.dp,
                                ),
                            contentAlignment = Alignment.TopStart,
                        ) {
                            if (chat.draft.isEmpty()) {
                                Text(
                                    if (chat.planModeActive) {
                                        if (en) "Describe the plan, or the task to complete…" else "描述计划，或输入要完成的任务…"
                                    } else {
                                        if (en) "What can I help with…" else "有什么可以帮忙的…"
                                    },
                                    color = c.caption,
                                    style = XType.base(15f * scale, 1.45f),
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            inner()
                        }
                    },
                )
                // Fixed toolbar: add / plan / compact on the left, primary action on the right.
                BoxWithConstraints(Modifier.fillMaxWidth()) {
                    val compactToolbar = maxWidth < 320.dp || configuration.fontScale > 1.25f
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = UiMetrics.composerToolbarHeight.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.Start,
                    ) {
                        XInlineIconButton(
                            icon = Icons.Outlined.Add,
                            contentDescription = if (en) "Add attachment" else "添加附件",
                            onClick = onPickFiles,
                            visualSize = UiMetrics.composerKey.dp,
                            iconSize = UiMetrics.composerAddIcon.dp,
                            tint = c.secondary,
                            touchSize = UiMetrics.composerToolbarIcon.dp,
                        )
                        if (compactToolbar) {
                            XInlineIconButton(
                                icon = Icons.Outlined.List,
                                contentDescription = if (en) "Plan mode" else "计划模式",
                                onClick = { container.chatController.setMode(!chat.planModeActive) },
                                enabled = !chat.planModePending,
                                visualSize = UiMetrics.composerKey.dp,
                                iconSize = 20.dp,
                                tint = if (chat.planModeActive) c.blue else c.secondary,
                                fill = if (chat.planModeActive) c.blueSoft else null,
                                touchSize = UiMetrics.composerToolbarIcon.dp,
                            )
                            XInlineIconButton(
                                icon = Icons.Outlined.Compress,
                                contentDescription = if (en) "Compact context" else "压缩上下文",
                                onClick = { container.chatController.compact() },
                                enabled = !running,
                                visualSize = UiMetrics.composerKey.dp,
                                iconSize = 20.dp,
                                tint = c.secondary,
                                touchSize = UiMetrics.composerToolbarIcon.dp,
                            )
                        } else {
                            XComposerToolbarPill(
                                label = if (chat.planModeActive) {
                                    if (en) "Plan ✓" else "计划 ✓"
                                } else {
                                    if (en) "Plan" else "/计划"
                                },
                                active = chat.planModeActive,
                                enabled = !chat.planModePending,
                                onClick = { container.chatController.setMode(!chat.planModeActive) },
                            )
                            Spacer(Modifier.width(2.dp))
                            XComposerToolbarPill(
                                label = if (en) "Compact" else "压缩",
                                active = false,
                                enabled = !running,
                                onClick = { container.chatController.compact() },
                            )
                        }
                        Spacer(Modifier.weight(1f))
                        ComposerPrimaryAction(
                            action = action,
                            busy = running,
                            busySend = busySend,
                            canSend = canSend,
                            submitting = chat.submitting,
                            onStop = { container.chatController.abort() },
                            onVoice = onSpeech,
                            onSend = send,
                            en = en,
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
    busy: Boolean,
    busySend: String,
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
            val label = when {
                !canSend || !busy -> if (en) "Send" else "发送"
                busySend == "now" -> if (en) "Steer now" else "立即插话"
                else -> if (en) "Add to queue" else "加入队列"
            }
            val showBusyLabel = busy && canSend
            if (showBusyLabel) {
                val shape = RoundedCornerShape(UiRadius.pill)
                Box(
                    Modifier
                        .heightIn(min = 48.dp)
                        .clip(shape)
                        .clickable(enabled = enabled, role = Role.Button, onClick = onSend)
                        .semantics { contentDescription = label }
                        .padding(horizontal = 2.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Row(
                        Modifier
                            .height(visual)
                            .background(if (enabled) c.text else c.surfaceStrong, shape)
                            .border(
                                UiRadius.hairline,
                                if (enabled) Color.Transparent else c.border,
                                shape,
                            )
                            .padding(horizontal = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        if (submitting) {
                            CircularProgressIndicator(
                                modifier = Modifier.size(14.dp),
                                strokeWidth = 2.dp,
                                color = c.caption,
                            )
                        } else {
                            Icon(
                                Icons.Outlined.ArrowUpward,
                                contentDescription = null,
                                tint = if (enabled) c.bg else c.caption,
                                modifier = Modifier.size(15.dp),
                            )
                        }
                        Text(
                            label,
                            color = if (enabled) c.bg else c.caption,
                            style = XType.caption(),
                            maxLines = 1,
                        )
                    }
                }
            } else {
                Box(
                    Modifier
                        .size(48.dp)
                        .clip(CircleShape)
                        .clickable(enabled = enabled, role = Role.Button, onClick = onSend)
                        .semantics { contentDescription = label },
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
}

@Composable
private fun XComposerToolbarPill(
    label: String,
    active: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(UiRadius.sm)
    Box(
        Modifier
            .heightIn(min = UiMetrics.composerToolbarHeight.dp)
            .clip(shape)
            .background(if (active) c.blueSoft else Color.Transparent, shape)
            .then(
                if (active) Modifier.border(UiRadius.hairline, c.blueBorder, shape) else Modifier,
            )
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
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
            style = XType.caption(),
            maxLines = 1,
        )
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
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        attachments.forEachIndexed { index, file ->
            Row(
                Modifier
                    .widthIn(max = UiMetrics.composerAttachmentMaxWidth.dp)
                    .height(48.dp)
                    .background(c.surfaceStrong, RoundedCornerShape(UiMetrics.composerAttachmentChipRadius.dp))
                    .border(1.dp, c.border, RoundedCornerShape(UiMetrics.composerAttachmentChipRadius.dp)),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Row(
                    Modifier
                        .height(48.dp)
                        .clickable { onOpen(file) }
                        .padding(start = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Icon(
                        Icons.Outlined.Description,
                        contentDescription = null,
                        tint = c.secondary,
                        modifier = Modifier.size(16.dp),
                    )
                    Text(
                        file.name.ifBlank { "附件" },
                        color = c.text,
                        style = XType.caption(),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.widthIn(max = 120.dp),
                    )
                    Text(
                        formatSize(file.bytes.size.toLong()),
                        color = c.tertiary,
                        style = XType.caption(),
                        maxLines = 1,
                    )
                }
                XInlineIconButton(
                    icon = Icons.Outlined.Close,
                    contentDescription = "移除附件",
                    onClick = { onRemove(index) },
                    visualSize = 32.dp,
                    iconSize = 16.dp,
                    tint = c.secondary,
                    touchSize = 44.dp,
                )
            }
        }
    }
}
