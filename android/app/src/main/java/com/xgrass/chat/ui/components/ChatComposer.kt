package com.xgrass.chat.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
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
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.FormatQuote
import androidx.compose.material.icons.outlined.Fullscreen
import androidx.compose.material.icons.outlined.FullscreenExit
import androidx.compose.material.icons.outlined.GraphicEq
import androidx.compose.material.icons.outlined.Keyboard
import androidx.compose.material.icons.outlined.CameraAlt
import androidx.compose.material.icons.outlined.PhoneInTalk
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.ScreenShare
import androidx.compose.material.icons.outlined.Send
import androidx.compose.material.icons.outlined.Stop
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
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.platform.LocalContext
import android.provider.Settings
import androidx.compose.ui.unit.dp
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.ChatController
import com.xgrass.chat.data.PreviewSource
import com.xgrass.chat.data.WorkspaceEntry
import com.xgrass.chat.domain.ChatState
import com.xgrass.chat.domain.ComposerCommands
import com.xgrass.chat.domain.ComposerSkill
import com.xgrass.chat.domain.HoldSpeak
import com.xgrass.chat.domain.HoldSpeakChrome
import com.xgrass.chat.domain.QueuedMessage
import com.xgrass.chat.ui.HoldSpeakHandle
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.PreviewRequest
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.XType
import com.xgrass.chat.ui.composerSeats
import com.xgrass.chat.ui.composerSendEnabled

internal fun composerShowsExpand(lineCount: Int, expanded: Boolean): Boolean = expanded || lineCount > 2

@Composable
fun ChatComposer(
    chat: ChatState,
    container: AppContainer,
    holdSpeak: HoldSpeakHandle,
    onPickFiles: () -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
    onPickMedia: () -> Unit,
    onPickCamera: () -> Unit = {},
    onOpenLiveAssist: (() -> Unit)? = null,
    onOpenVoiceCall: (() -> Unit)? = null,
    enableSkills: Boolean = false,
    skills: List<ComposerSkill> = emptyList(),
    onChooseSkill: (ComposerSkill) -> Unit = {},
    onCompact: () -> Unit = { container.chatController.compact() },
    onHoldOverlay: (HoldSpeakChrome) -> Unit = {},
    onSetMode: (Boolean) -> Unit = { container.chatController.setMode(it) },
    onSend: () -> Boolean = { container.chatController.sendCurrentDraft() },
    onAbort: () -> Unit = { container.chatController.abort() },
    onUpdateDraft: (String) -> Unit = { container.chatController.updateDraft(it, chat.streamGeneration) },
    onAddMention: (WorkspaceEntry) -> Unit = { container.chatController.addMention(it) },
    onRemoveMention: (WorkspaceEntry) -> Unit = { container.chatController.removeMention(it) },
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val controller = container.chatController
    val canSend = chat.draft.isNotBlank() || chat.draftAttachments.isNotEmpty() ||
        chat.draftMentions.isNotEmpty() || chat.draftQuotes.isNotEmpty()
    var voiceHoldMode by rememberSaveable(chat.streamGeneration) { mutableStateOf(false) }
    var holding by remember { mutableStateOf(false) }
    var cancelling by remember { mutableStateOf(false) }
    val holdChrome = HoldSpeakChrome(
        active = holding || holdSpeak.recording,
        cancelling = cancelling,
        level = holdSpeak.level,
    )
    LaunchedEffect(holdChrome) { onHoldOverlay(holdChrome) }
    val seats = composerSeats(
        chat.busy,
        canSend,
        speechAvailable = true,
        recording = holding || holdSpeak.recording || holdSpeak.transcribing,
    )
    var inputFocused by remember { mutableStateOf(false) }
    var fieldValue by remember(chat.streamGeneration) { mutableStateOf(TextFieldValue(chat.draft)) }
    val composing = fieldValue.composition != null
    val context = LocalContext.current
    val reduceMotion = remember(context) {
        Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
    }
    var expanded by rememberSaveable(chat.streamGeneration) { mutableStateOf(false) }
    var lineCount by remember { mutableIntStateOf(1) }
    var editingQueueId by remember { mutableStateOf<String?>(null) }
    var editingQueueText by remember { mutableStateOf("") }
    val showExpand = chat.draft.isNotEmpty() && composerShowsExpand(lineCount, expanded)
    val compactLine = !expanded && lineCount <= 1 && chat.draftAttachments.isEmpty() &&
        chat.draftMentions.isEmpty() && chat.draftQuotes.isEmpty()
    val panelShape = RoundedCornerShape(if (compactLine) UiMetrics.composerRadius.dp else UiMetrics.composerMultilineRadius.dp)
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val density = LocalDensity.current
    val windowHeight = with(density) { LocalWindowInfo.current.containerSize.height.toDp() }
    val imeHeight = WindowInsets.ime.asPaddingValues().calculateBottomPadding()
    val available = windowHeight - imeHeight - 160.dp -
        (if (chat.draftAttachments.isEmpty()) 0.dp else 74.dp) -
        (if (chat.planModeActive) 54.dp else 0.dp) -
        (if (chat.draftMentions.isEmpty() && chat.draftQuotes.isEmpty()) 0.dp else 54.dp)
    val fieldStyle = XType.chatBody(chatFontScale()).copy(color = c.text)
    val lineHeight = with(density) { fieldStyle.lineHeight.toDp() }
    val maxLines = UiMetrics.composerMaxLines(available.value, lineHeight.value)
    val expandedHeight = minOf(if (windowHeight < 500.dp) 180.dp else 248.dp, available.coerceAtLeast(96.dp))
    val placeholder = if (en) "Message…" else "发消息…"

    LaunchedEffect(chat.draft) {
        if (fieldValue.text != chat.draft) {
            fieldValue = TextFieldValue(chat.draft, TextRange(chat.draft.length))
        }
    }

    val slashQuery = ComposerCommands.slashQuery(chat.draft)
    val slashItems = slashQuery?.let { ComposerCommands.filterBuiltinCommands(it) }
    val skillItems = if (enableSkills && slashQuery != null) ComposerCommands.filterSkills(skills, slashQuery) else emptyList()
    val mention = if (slashQuery == null) ComposerCommands.mentionQuery(chat.draft, chat.draft.length) else null
    var mentionItems by remember { mutableStateOf<List<WorkspaceEntry>>(emptyList()) }
    var mentionLoading by remember { mutableStateOf(false) }
    LaunchedEffect(mention?.query) {
        val active = mention
        if (active == null) {
            mentionItems = emptyList()
            mentionLoading = false
        } else {
            mentionLoading = true
            mentionItems = controller.fetchWorkspaceEntries(active.query, 30)
            mentionLoading = false
        }
    }

    LaunchedEffect(chat.draft.isEmpty()) {
        if (chat.draft.isEmpty()) {
            expanded = false
            lineCount = 1
        }
    }

    Column(
        Modifier.widthIn(max = UiMetrics.composerMaxWidth.dp).fillMaxWidth()
            .padding(horizontal = UiMetrics.composerInset.dp)
            .padding(bottom = UiMetrics.composerPadBottom.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        if (chat.queued.isNotEmpty()) {
            QueuedPanel(
                messages = chat.queued,
                editingId = editingQueueId,
                editingText = editingQueueText,
                onEditingText = { editingQueueText = it },
                onStartEdit = { message ->
                    editingQueueId = message.id
                    editingQueueText = message.text
                },
                onCancelEdit = { editingQueueId = null; editingQueueText = "" },
                onCommitEdit = { id ->
                    controller.updateQueued(id, editingQueueText)
                    editingQueueId = null
                    editingQueueText = ""
                },
                onRemove = { id ->
                    if (editingQueueId == id) editingQueueId = null
                    controller.removeQueued(id)
                },
                onSendNow = { id -> controller.sendQueuedNow(id) },
            )
        }

        // Anchored above the input (never covering the field): `/` and `@` pickers.
        if (slashItems != null) {
            PickerCard {
                PickerHead(if (en) "Commands" else "内置命令")
                if (slashItems.isEmpty() && skillItems.isEmpty()) {
                    PickerEmpty(if (en) "No matching commands" else "没有匹配的命令")
                } else {
                    for (command in slashItems) {
                        PickerRow(onClick = {
                            val rest = ComposerCommands.stripSlashToken(chat.draft)
                            when (command.name) {
                                "compact" -> {
                                    onUpdateDraft("")
                                    onCompact()
                                }
                                "plan" -> {
                                    onUpdateDraft(rest)
                                    onSetMode(true)
                                }
                                "agent" -> {
                                    onUpdateDraft(rest)
                                    onSetMode(false)
                                }
                            }
                        }) {
                            Text("/${command.name}", color = c.text, style = MaterialTheme.typography.bodyMedium,
                                fontWeight = FontWeight.Medium)
                            Text(if (en) command.descriptionEn else command.descriptionZh,
                                color = c.secondary, style = XType.caption(),
                                maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                        }
                    }
                    if (skillItems.isNotEmpty()) {
                        PickerHead(if (en) "Skills" else "技能")
                        for (skill in skillItems) {
                            PickerRow(onClick = { onChooseSkill(skill) }) {
                                Text("/${skill.name}", color = c.text, style = MaterialTheme.typography.bodyMedium,
                                    fontWeight = FontWeight.Medium)
                                Text(skill.description, color = c.secondary, style = XType.caption(),
                                    maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                            }
                        }
                    }
                }
            }
        }
        if (mention != null) {
            PickerCard {
                PickerHead(if (en) "References" else "引用工作区文件或文件夹")
                if (mentionLoading) {
                    PickerEmpty(if (en) "Searching…" else "正在搜索…")
                } else if (mentionItems.isEmpty()) {
                    PickerEmpty(if (en) "No matching files or folders" else "没有匹配的文件或文件夹")
                } else {
                    for (entry in mentionItems) {
                        PickerRow(onClick = {
                            val stripped = ComposerCommands.stripMentionQuery(chat.draft, mention)
                            onUpdateDraft(stripped.text)
                            onAddMention(WorkspaceEntry(entry.path, entry.kind))
                        }) {
                            Icon(
                                if (entry.kind == "dir") Icons.Outlined.Folder else Icons.Outlined.Description,
                                contentDescription = null,
                                tint = c.tertiary,
                                modifier = Modifier.size(16.dp),
                            )
                            Text(
                                if (entry.kind == "dir") "${entry.path}/" else entry.path,
                                color = c.text,
                                style = MaterialTheme.typography.bodyMedium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f),
                            )
                        }
                    }
                }
            }
        }

        if (chat.planModeActive) {
            val chip = RoundedCornerShape(16.dp)
            val exitLabel = if (en) "Exit plan mode" else "退出计划模式"
            Row(
                Modifier.clip(chip).background(c.surface).border(UiRadius.hairline, c.borderStrong, chip)
                    .clickable(role = Role.Button) { onSetMode(false) }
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

        if (chat.draftMentions.isNotEmpty() || chat.draftQuotes.isNotEmpty()) {
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                chat.draftQuotes.forEachIndexed { index, quote ->
                    ComposerChip(
                        icon = { Icon(Icons.Outlined.FormatQuote, null, tint = c.tertiary, modifier = Modifier.size(14.dp)) },
                        label = quote.lineSequence().firstOrNull().orEmpty().take(24).ifEmpty { if (en) "Quote" else "引用" },
                        removeLabel = if (en) "Remove quote" else "移除引用",
                        onRemove = { controller.removeQuote(index) },
                    )
                }
                chat.draftMentions.forEach { entry ->
                    ComposerChip(
                        icon = {
                            Icon(
                                if (entry.kind == "dir") Icons.Outlined.Folder else Icons.Outlined.Description,
                                null, tint = c.blue, modifier = Modifier.size(14.dp),
                            )
                        },
                        label = "@${entry.path}",
                        removeLabel = if (en) "Remove reference" else "移除引用",
                        onRemove = { onRemoveMention(entry) },
                    )
                }
            }
        }

        val glow = inputFocused && !reduceMotion
        val shadowAlpha = if (glow) 0.28f else UiMetrics.composerShadowAlpha(c.dark)
        val shadowTint = if (glow) c.green else androidx.compose.ui.graphics.Color.Black
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.BottomCenter) {
        Column(
            Modifier.fillMaxWidth()
                .shadow(
                    if (glow) 8.dp else UiMetrics.composerShadow.dp,
                    panelShape,
                    clip = false,
                    ambientColor = shadowTint.copy(alpha = shadowAlpha),
                    spotColor = shadowTint.copy(alpha = shadowAlpha * 0.85f),
                )
                .clip(panelShape)
                .chatSurface(ChatSurface.Composer)
                .border(
                    1.dp,
                    if (inputFocused) c.green.copy(alpha = 0.45f)
                    else c.text.copy(alpha = UiMetrics.composerBorderAlpha(c.dark)),
                    panelShape,
                )
                .padding(UiMetrics.composerInnerPadding.dp),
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
                if (chat.draft.isEmpty() || voiceHoldMode) {
                    ComposerAddMenu(
                        onPickFiles = onPickFiles,
                        onPickMedia = onPickMedia,
                        onPickCamera = onPickCamera,
                        onOpenLiveAssist = onOpenLiveAssist,
                        onOpenVoiceCall = onOpenVoiceCall,
                        canPick = chat.draftAttachments.size < 8,
                        onPlan = { onSetMode(true) },
                        en = en,
                    )
                }
                if (voiceHoldMode) {
                    HoldSpeakPad(
                        modifier = Modifier.weight(1f),
                        holding = holding,
                        en = en,
                        onBegin = {
                            holding = true
                            cancelling = false
                            holdSpeak.begin()
                        },
                        onMove = { translationY ->
                            cancelling = HoldSpeak.cancelling(translationY)
                        },
                        onEnd = {
                            val send = !cancelling
                            holding = false
                            cancelling = false
                            holdSpeak.complete(send)
                        },
                    )
                } else {
                BasicTextField(
                    value = fieldValue,
                    onValueChange = { next ->
                        fieldValue = next
                        if (next.text.isEmpty() && chat.draftMentions.isNotEmpty() && chat.draft.isEmpty()) {
                            onRemoveMention(chat.draftMentions.last())
                        } else {
                            onUpdateDraft(next.text)
                        }
                    },
                    modifier = Modifier.weight(1f)
                        .padding(start = if (chat.draft.isEmpty()) 0.dp else 12.dp)
                        .then(if (expanded) Modifier.height(expandedHeight) else Modifier.heightIn(min = 48.dp))
                        .semantics { contentDescription = placeholder }
                        .onFocusChanged { inputFocused = it.isFocused },
                    textStyle = fieldStyle,
                    cursorBrush = SolidColor(c.primary),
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
                }
                Column {
                    if (showExpand && !voiceHoldMode) {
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
                    ComposerSeatActions(
                        seats = seats,
                        voiceHoldMode = voiceHoldMode,
                        sendEnabled = composerSendEnabled(canSend, chat.submitting),
                        sendLabel = when {
                            seats.sendIsStop -> if (en) "Stop" else "停止"
                            !chat.busy -> if (en) "Send" else "发送"
                            busyNow -> if (en) "Steer now" else "插话"
                            else -> if (en) "Add to queue" else "排队"
                        },
                        holdLocked = holding || holdSpeak.recording,
                        onEnterVoice = {
                            voiceHoldMode = true
                            inputFocused = false
                            focusManager.clearFocus()
                            keyboard?.hide()
                        },
                        onExitVoice = {
                            if (holding || holdSpeak.recording) holdSpeak.complete(false)
                            holding = false
                            cancelling = false
                            voiceHoldMode = false
                        },
                        onSend = {
                            if (composing) return@ComposerSeatActions
                            if (seats.sendIsStop) {
                                onAbort()
                            } else if (onSend()) {
                                expanded = false
                                focusManager.clearFocus()
                                keyboard?.hide()
                            }
                        },
                    )
                }
            }
        }
        }
    }
}

@Composable
private fun PickerCard(content: @Composable () -> Unit) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(UiRadius.group)
    Column(
        Modifier.fillMaxWidth().clip(shape).background(c.surface)
            .border(UiRadius.hairline, c.borderStrong, shape),
    ) { content() }
}

@Composable
private fun PickerHead(text: String) {
    val c = LocalXColors.current
    Text(
        text,
        color = c.tertiary,
        style = MaterialTheme.typography.labelSmall,
        fontWeight = FontWeight.SemiBold,
        modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
    )
}

@Composable
private fun PickerEmpty(text: String) {
    val c = LocalXColors.current
    Text(text, color = c.tertiary, style = XType.caption(),
        modifier = Modifier.padding(horizontal = 12.dp, vertical = 12.dp))
}

@Composable
private fun PickerRow(onClick: () -> Unit, content: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        content = content,
    )
}

@Composable
private fun ComposerChip(
    icon: @Composable () -> Unit,
    label: String,
    removeLabel: String,
    onRemove: () -> Unit,
) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(UiRadius.pill)
    Row(
        Modifier.heightIn(min = 48.dp).clip(shape).background(c.surface)
            .border(UiRadius.hairline, c.borderStrong, shape)
            .padding(start = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        icon()
        Text(label, color = c.text, style = XType.caption(), maxLines = 1,
            overflow = TextOverflow.Ellipsis, modifier = Modifier.widthIn(max = 160.dp))
        Box(
            Modifier.size(48.dp).clickable(role = Role.Button, onClick = onRemove)
                .semantics { contentDescription = removeLabel },
            contentAlignment = Alignment.Center,
        ) {
            Icon(Icons.Outlined.Close, contentDescription = null, tint = c.tertiary, modifier = Modifier.size(14.dp))
        }
    }
}

@Composable
private fun QueuedPanel(
    messages: List<QueuedMessage>,
    editingId: String?,
    editingText: String,
    onEditingText: (String) -> Unit,
    onStartEdit: (QueuedMessage) -> Unit,
    onCancelEdit: () -> Unit,
    onCommitEdit: (String) -> Unit,
    onRemove: (String) -> Unit,
    onSendNow: (String) -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val shape = RoundedCornerShape(UiRadius.group)
    Column(
        Modifier.fillMaxWidth().clip(shape).background(c.surface)
            .border(UiRadius.hairline, c.border, shape).padding(vertical = 4.dp),
    ) {
        Text(
            if (en) "Queued (${messages.size})" else "排队（${messages.size}）",
            color = c.tertiary,
            style = MaterialTheme.typography.labelSmall,
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
        )
        messages.forEach { message ->
            val editing = editingId == message.id
            Row(
                Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(horizontal = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                if (editing) {
                    BasicTextField(
                        value = editingText,
                        onValueChange = onEditingText,
                        modifier = Modifier.weight(1f).padding(horizontal = 4.dp),
                        textStyle = MaterialTheme.typography.bodyMedium.copy(color = c.text),
                        cursorBrush = SolidColor(c.primary),
                        maxLines = 3,
                        decorationBox = { inner -> Box(Modifier.padding(vertical = 8.dp)) { inner() } },
                    )
                    XInlineIconButton(
                        icon = Icons.Outlined.Check,
                        contentDescription = if (en) "Save queued message" else "保存排队消息",
                        onClick = { onCommitEdit(message.id) },
                        iconSize = 18.dp, visualSize = 44.dp, tint = c.blue,
                    )
                    XInlineIconButton(
                        icon = Icons.Outlined.Close,
                        contentDescription = if (en) "Cancel edit" else "取消编辑",
                        onClick = onCancelEdit,
                        iconSize = 18.dp, visualSize = 44.dp, tint = c.tertiary,
                    )
                } else {
                    Text(
                        message.text.ifBlank { if (en) "(attachments)" else "（附件）" },
                        color = c.text,
                        style = MaterialTheme.typography.bodyMedium,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    XInlineIconButton(
                        icon = Icons.Outlined.Edit,
                        contentDescription = if (en) "Edit queued message" else "编辑排队消息",
                        onClick = { onStartEdit(message) },
                        iconSize = 18.dp, visualSize = 44.dp, tint = c.secondary,
                    )
                    XInlineIconButton(
                        icon = Icons.Outlined.Delete,
                        contentDescription = if (en) "Delete queued message" else "删除排队消息",
                        onClick = { onRemove(message.id) },
                        iconSize = 18.dp, visualSize = 44.dp, tint = c.red,
                    )
                    XInlineIconButton(
                        icon = Icons.Outlined.Send,
                        contentDescription = if (en) "Send queued message now" else "立即发送",
                        onClick = { onSendNow(message.id) },
                        iconSize = 18.dp, visualSize = 44.dp, tint = c.blue,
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
    onPickCamera: () -> Unit,
    onOpenLiveAssist: (() -> Unit)?,
    onOpenVoiceCall: (() -> Unit)?,
    canPick: Boolean,
    onPlan: () -> Unit,
    en: Boolean,
) {
    val c = LocalXColors.current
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
                text = { Text(if (en) "Camera" else "拍照") },
                leadingIcon = { Icon(Icons.Outlined.CameraAlt, null) },
                enabled = canPick,
                onClick = { open = false; onPickCamera() },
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
                onClick = { open = false; onPlan() },
            )
            if (onOpenVoiceCall != null) {
                DropdownMenuItem(
                    text = { Text(if (en) "Voice call" else "语音通话") },
                    leadingIcon = { Icon(Icons.Outlined.PhoneInTalk, null) },
                    onClick = { open = false; onOpenVoiceCall() },
                )
            }
            if (onOpenLiveAssist != null) {
                DropdownMenuItem(
                    text = { Text(if (en) "Live assist" else "实时协助") },
                    leadingIcon = { Icon(Icons.Outlined.ScreenShare, null) },
                    onClick = { open = false; onOpenLiveAssist() },
                )
            }
        }
    }
}

@Composable
private fun HoldSpeakPad(
    modifier: Modifier,
    holding: Boolean,
    en: Boolean,
    onBegin: () -> Unit,
    onMove: (Float) -> Unit,
    onEnd: () -> Unit,
) {
    val c = LocalXColors.current
    val label = if (en) "Hold to talk" else "按住说话"
    Box(
        modifier
            .heightIn(min = 48.dp)
            .pointerInput(Unit) {
                awaitEachGesture {
                    val down = awaitFirstDown()
                    onBegin()
                    drag(down.id) { change ->
                        onMove(change.position.y - down.position.y)
                        change.consume()
                    }
                    onEnd()
                }
            }
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            color = c.text.copy(alpha = if (holding) 0f else 1f),
            style = XType.chatBody(1f),
            fontWeight = FontWeight.Medium,
        )
    }
}

@Composable
private fun ComposerSeatActions(
    seats: com.xgrass.chat.ui.ComposerSeats,
    voiceHoldMode: Boolean,
    sendEnabled: Boolean,
    sendLabel: String,
    holdLocked: Boolean,
    onEnterVoice: () -> Unit,
    onExitVoice: () -> Unit,
    onSend: () -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    Row(verticalAlignment = Alignment.CenterVertically) {
        if (voiceHoldMode) {
            val keyboardLabel = if (en) "Keyboard" else "键盘输入"
            Box(
                Modifier.size(48.dp).clip(CircleShape)
                    .clickable(enabled = !holdLocked, role = Role.Button, onClick = onExitVoice)
                    .semantics { contentDescription = keyboardLabel },
                contentAlignment = Alignment.Center,
            ) {
                Box(
                    Modifier.size(UiMetrics.composerKey.dp).border(1.dp, c.borderStrong, CircleShape),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(Icons.Outlined.Keyboard, contentDescription = null, tint = c.text, modifier = Modifier.size(18.dp))
                }
            }
        } else if (seats.showMic) {
            val micLabel = if (en) "Voice input" else "语音输入"
            Box(
                Modifier.size(48.dp).clip(CircleShape).clickable(role = Role.Button, onClick = onEnterVoice)
                    .semantics { contentDescription = micLabel },
                contentAlignment = Alignment.Center,
            ) {
                Box(
                    Modifier.size(UiMetrics.composerKey.dp).border(1.dp, c.borderStrong, CircleShape),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(Icons.Outlined.GraphicEq, contentDescription = null, tint = c.text, modifier = Modifier.size(18.dp))
                }
            }
        }
        if (seats.showSend) {
            val fill = when {
                seats.sendIsStop -> c.red
                sendEnabled -> c.primary
                else -> c.surfaceStrong
            }
            val tint = when {
                seats.sendIsStop -> c.onDanger
                sendEnabled -> c.primaryForeground
                else -> c.caption
            }
            Box(
                Modifier.size(48.dp).clip(CircleShape)
                    .clickable(enabled = seats.sendIsStop || sendEnabled, role = Role.Button, onClick = onSend)
                    .semantics { contentDescription = sendLabel },
                contentAlignment = Alignment.Center,
            ) {
                Box(Modifier.size(UiMetrics.composerKey.dp).background(fill, CircleShape), contentAlignment = Alignment.Center) {
                    Icon(
                        if (seats.sendIsStop) Icons.Outlined.Stop else Icons.Outlined.ArrowUpward,
                        contentDescription = null,
                        tint = tint,
                        modifier = Modifier.size(20.dp),
                    )
                }
            }
        }
    }
}
