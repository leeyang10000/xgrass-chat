package com.xgrass.chat.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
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
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.ArrowUpward
import androidx.compose.material.icons.outlined.Assignment
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Compress
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Fullscreen
import androidx.compose.material.icons.outlined.FullscreenExit
import androidx.compose.material.icons.outlined.GraphicEq
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.Stop
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.ChatController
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

internal fun composerShowsExpand(lineCount: Int, expanded: Boolean): Boolean = expanded || lineCount > 2

@Composable
fun ChatComposer(
    chat: ChatState,
    container: AppContainer,
    recording: Boolean,
    onPickFiles: () -> Unit,
    onSpeech: () -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
    onPickMedia: () -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val controller = container.chatController
    val canSend = chat.draft.isNotBlank() || chat.draftAttachments.isNotEmpty()
    val action = composerAction(chat.busy, canSend, recording)
    var inputFocused by remember { mutableStateOf(false) }
    var expanded by rememberSaveable(chat.streamGeneration) { mutableStateOf(false) }
    var lineCount by remember { mutableIntStateOf(1) }
    val showExpand = chat.draft.isNotEmpty() && composerShowsExpand(lineCount, expanded)
    val compactLine = !expanded && lineCount <= 1 && chat.draftAttachments.isEmpty()
    val panelShape = RoundedCornerShape(if (compactLine) UiMetrics.composerRadius.dp else UiMetrics.composerMultilineRadius.dp)
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val density = LocalDensity.current
    val windowHeight = with(density) { LocalWindowInfo.current.containerSize.height.toDp() }
    val imeHeight = WindowInsets.ime.asPaddingValues().calculateBottomPadding()
    val available = windowHeight - imeHeight - 160.dp -
        (if (chat.draftAttachments.isEmpty()) 0.dp else 74.dp) - (if (chat.planModeActive) 54.dp else 0.dp)
    val fieldStyle = XType.base(UiMetrics.composerTextSize * chatFontScale(), 1.4f).copy(color = c.text)
    val lineHeight = with(density) { fieldStyle.lineHeight.toDp() }
    val maxLines = UiMetrics.composerMaxLines(available.value, lineHeight.value)
    val expandedHeight = minOf(if (windowHeight < 500.dp) 180.dp else 248.dp, available.coerceAtLeast(96.dp))
    val placeholder = if (en) "Message…" else "发消息…"
    LaunchedEffect(chat.draft.isEmpty()) {
        if (chat.draft.isEmpty()) {
            expanded = false
            lineCount = 1
        }
    }

    Column(
        Modifier.widthIn(max = UiMetrics.composerMaxWidth.dp).fillMaxWidth()
            .padding(horizontal = UiMetrics.readingGutter.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        if (chat.planModeActive) {
            val chip = RoundedCornerShape(16.dp)
            val exitLabel = if (en) "Exit plan mode" else "退出计划模式"
            Row(
                Modifier.clip(chip).background(c.surface).border(UiRadius.hairline, c.borderStrong, chip)
                    .clickable(enabled = !chat.planModePending, role = Role.Button) { controller.setMode(false) }
                    .semantics { contentDescription = exitLabel }
                    .padding(horizontal = 12.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(Icons.Outlined.Assignment, null, tint = c.text, modifier = Modifier.size(16.dp))
                Text(if (en) "Plan" else "计划", style = MaterialTheme.typography.bodyMedium, color = c.text, fontWeight = FontWeight.Medium)
                Icon(Icons.Outlined.Close, null, tint = c.tertiary, modifier = Modifier.size(14.dp))
            }
        }
        Column(
            Modifier.fillMaxWidth().shadow(4.dp, panelShape, clip = false)
                .background(c.surface, panelShape)
                .border(UiRadius.hairline, if (inputFocused) c.blueBorder else c.borderStrong, panelShape)
                .padding(horizontal = 6.dp, vertical = 8.dp),
        ) {
            if (chat.draftAttachments.isNotEmpty()) {
                Row(
                    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 10.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    chat.draftAttachments.forEachIndexed { index, file ->
                        DraftAttachment(
                            file = file,
                            onRemove = { controller.removeAttachment(index) },
                            onOpen = { file.uri?.let { onOpenPreview(PreviewRequest(PreviewSource.LocalContent(it, file.name, file.mime.orEmpty()))) } },
                        )
                    }
                }
            }
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(4.dp),
                verticalAlignment = if (compactLine) Alignment.CenterVertically else Alignment.Bottom,
            ) {
                if (chat.draft.isEmpty()) {
                    ComposerAddMenu(
                        onPickFiles = onPickFiles,
                        onPickMedia = onPickMedia,
                        canPick = chat.draftAttachments.size < 8,
                        canPlan = !chat.planModePending && !chat.planModeActive,
                        onPlan = { controller.setMode(true) },
                        canCompact = !chat.busy,
                        onCompact = { controller.compact() },
                    )
                }
                BasicTextField(
                    value = chat.draft,
                    onValueChange = { controller.updateDraft(it, chat.streamGeneration) },
                    modifier = Modifier.weight(1f)
                        .padding(start = if (chat.draft.isEmpty()) 0.dp else 12.dp)
                        .then(if (expanded) Modifier.height(expandedHeight) else Modifier.heightIn(min = 48.dp))
                        .semantics { contentDescription = placeholder }
                        .onFocusChanged { inputFocused = it.isFocused },
                    textStyle = fieldStyle,
                    cursorBrush = SolidColor(c.blue),
                    maxLines = if (expanded) Int.MAX_VALUE else maxLines,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Default),
                    onTextLayout = { lineCount = it.lineCount },
                    decorationBox = { inner ->
                        Box(
                            Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(horizontal = 2.dp, vertical = 12.dp),
                            contentAlignment = if (compactLine) Alignment.CenterStart else Alignment.TopStart,
                        ) {
                            if (chat.draft.isEmpty()) {
                                Text(placeholder, color = c.tertiary, style = fieldStyle, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                            inner()
                        }
                    },
                )
                Column {
                    if (showExpand) {
                        XInlineIconButton(
                            icon = if (expanded) Icons.Outlined.FullscreenExit else Icons.Outlined.Fullscreen,
                            contentDescription = if (expanded) (if (en) "Collapse input" else "收起输入框") else (if (en) "Expand input" else "展开输入框"),
                            onClick = { expanded = !expanded },
                            iconSize = 18.dp,
                            tint = c.secondary,
                        )
                        val fieldHeight = if (expanded) expandedHeight else lineHeight * minOf(lineCount, maxLines).toFloat() + 24.dp
                        Spacer(Modifier.height((fieldHeight - 96.dp).coerceAtLeast(0.dp)))
                    }
                    val busyNow = chat.busy && container.store.getPref(ChatController.KEY_BUSY_SEND, "queue") == "now"
                    ComposerPrimaryAction(
                        action = action,
                        recording = recording,
                        enabled = action != ComposerAction.Send || composerSendEnabled(canSend, chat.submitting),
                        submitting = chat.submitting && action == ComposerAction.Send,
                        sendLabel = when {
                            !chat.busy -> if (en) "Send" else "发送"
                            busyNow -> if (en) "Steer now" else "插话"
                            else -> if (en) "Add to queue" else "排队"
                        },
                        onClick = {
                            when (action) {
                                ComposerAction.Stop -> if (recording) onSpeech() else controller.abort()
                                ComposerAction.Voice -> onSpeech()
                                ComposerAction.Send -> if (controller.sendCurrentDraft()) {
                                    expanded = false
                                    focusManager.clearFocus()
                                    keyboard?.hide()
                                }
                            }
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun ComposerAddMenu(
    onPickFiles: () -> Unit,
    onPickMedia: () -> Unit,
    canPick: Boolean,
    canPlan: Boolean,
    onPlan: () -> Unit,
    canCompact: Boolean,
    onCompact: () -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    var open by remember { mutableStateOf(false) }
    Box {
        XInlineIconButton(
            icon = Icons.Outlined.Add,
            contentDescription = if (en) "Add" else "添加",
            onClick = { open = true },
            visualSize = 34.dp,
            iconSize = 22.dp,
            fill = c.surfaceStrong,
            tint = c.text,
        )
        DropdownMenu(expanded = open, onDismissRequest = { open = false }, containerColor = c.surface) {
            DropdownMenuItem(
                text = { Text(if (en) "Photos & Videos" else "照片与视频") },
                leadingIcon = { Icon(Icons.Outlined.PhotoLibrary, null) },
                enabled = canPick,
                onClick = { open = false; onPickMedia() },
            )
            DropdownMenuItem(
                text = { Text(if (en) "Files" else "文件") },
                leadingIcon = { Icon(Icons.Outlined.Description, null) },
                enabled = canPick,
                onClick = { open = false; onPickFiles() },
            )
            DropdownMenuItem(
                text = { Text(if (en) "Plan" else "计划") },
                leadingIcon = { Icon(Icons.Outlined.Assignment, null) },
                enabled = canPlan,
                onClick = { open = false; onPlan() },
            )
            DropdownMenuItem(
                text = { Text(if (en) "Compact context" else "压缩上下文") },
                leadingIcon = { Icon(Icons.Outlined.Compress, null) },
                enabled = canCompact,
                onClick = { open = false; onCompact() },
            )
        }
    }
}

@Composable
private fun ComposerPrimaryAction(
    action: ComposerAction,
    recording: Boolean,
    enabled: Boolean,
    submitting: Boolean,
    sendLabel: String,
    onClick: () -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val label = when (action) {
        ComposerAction.Stop -> if (recording) (if (en) "Stop voice input" else "停止语音输入") else (if (en) "Stop" else "停止")
        ComposerAction.Voice -> if (en) "Voice input" else "语音输入"
        ComposerAction.Send -> sendLabel
    }
    val fill = when {
        !enabled -> c.surfaceStrong
        action == ComposerAction.Stop -> c.red
        else -> c.blue
    }
    val tint = if (!enabled) c.caption else if (c.dark) c.bg else Color.White
    Box(
        Modifier.size(48.dp).clip(CircleShape).clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.size(UiMetrics.composerKey.dp).background(fill, CircleShape), contentAlignment = Alignment.Center) {
            if (submitting) {
                CircularProgressIndicator(modifier = Modifier.size(16.dp), strokeWidth = 2.dp, color = tint)
            } else {
                val icon = when (action) {
                    ComposerAction.Stop -> Icons.Outlined.Stop
                    ComposerAction.Voice -> Icons.Outlined.GraphicEq
                    ComposerAction.Send -> Icons.Outlined.ArrowUpward
                }
                Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(20.dp))
            }
        }
    }
}
