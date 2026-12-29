@file:OptIn(
    androidx.compose.foundation.layout.ExperimentalLayoutApi::class,
    androidx.compose.foundation.ExperimentalFoundationApi::class,
    androidx.compose.material3.ExperimentalMaterial3Api::class,
)

package com.xgrass.chat.ui

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import android.Manifest
import android.content.pm.PackageManager
import java.io.File
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.layout.LazyLayoutCacheWindow
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.draw.shadow
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ArrowDownward
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.FormatListBulleted
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.PendingAttachment
import com.xgrass.chat.data.PreviewSource
import com.xgrass.chat.ui.components.ApprovalCardView
import com.xgrass.chat.ui.components.ChatComposer
import com.xgrass.chat.ui.components.ChatDrawer
import com.xgrass.chat.ui.components.ChatCodeBlockState
import com.xgrass.chat.domain.turnJumpItems
import com.xgrass.chat.ui.components.ChatTimeline
import com.xgrass.chat.ui.components.LocalChatCodeBlockState
import com.xgrass.chat.ui.components.MarkdownRenderCache
import com.xgrass.chat.ui.components.ChatTopBar
import com.xgrass.chat.ui.components.EmptyChatState
import com.xgrass.chat.ui.components.LoadingChatState
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.PlanReviewCardView
import com.xgrass.chat.ui.components.QuestionCardView
import com.xgrass.chat.ui.components.XInlineIconButton
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
@Composable
fun ChatScreen(
    container: AppContainer,
    modifier: Modifier = Modifier,
    focused: Boolean = true,
    drawerOpen: Boolean = false,
    onOpenDrawer: () -> Unit = {},
    onCloseDrawer: () -> Unit = {},
    onOpenConnection: () -> Unit,
    onOpenSettings: () -> Unit,
    onOpenApps: () -> Unit,
    onOpenTask: (Int) -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    val en = locale == "en"
    fun L(zh: String, enText: String) = if (en) enText else zh
    val context = LocalContext.current
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val scope = rememberCoroutineScope()
    val session by container.nodeManager.info.collectAsState()
    val chat by container.chatController.stateFlow.collectAsState()
    // Render cache covers the previous, current and next message viewport (three screens).
    val listState = androidx.compose.runtime.key(chat.streamGeneration) {
        rememberLazyListState(cacheWindow = LazyLayoutCacheWindow(aheadFraction = 1f, behindFraction = 1f))
    }
    val density = LocalDensity.current
    val chatState = rememberUpdatedState(chat)
    val defaultCollapsed by container.settingsRepository.codeBlockCollapsed.collectAsState()
    val codeBlockState = remember(session?.generation) { ChatCodeBlockState() }
    LaunchedEffect(defaultCollapsed) { codeBlockState.defaultCollapsed = defaultCollapsed }
    DisposableEffect(session?.generation) {
        MarkdownRenderCache.clear()
        onDispose { MarkdownRenderCache.clear() }
    }

    var attachError by remember(session?.generation) { mutableStateOf<String?>(null) }
    var followBottom by remember(session?.generation) { mutableStateOf(true) }
    var showBackToBottom by remember(session?.generation) { mutableStateOf(false) }
    var showJump by remember(session?.generation) { mutableStateOf(false) }
    val jumpItems = remember(chat.entries) { turnJumpItems(chat.entries) }
    // Suppress local notifications while the chat for this node is actually focused.
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner, session?.harnessId, focused) {
        val harnessId = session?.harnessId
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_START -> if (focused && harnessId != null) container.notifications.setChatFocused(harnessId, true)
                Lifecycle.Event.ON_STOP -> container.notifications.setChatFocused(harnessId, false)
                else -> Unit
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        if (focused && lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED) && harnessId != null) {
            container.notifications.setChatFocused(harnessId, true)
        }
        onDispose {
            lifecycleOwner.lifecycle.removeObserver(observer)
            container.notifications.setChatFocused(harnessId, false)
        }
    }

    suspend fun alignLastEnd() {
        val count = chatState.value.entries.size
        if (count == 0) return
        val lastIndex = count - 1
        val before = listState.layoutInfo
        if (before.visibleItemsInfo.lastOrNull()?.index != lastIndex) {
            listState.scrollToItem(lastIndex)
            withFrameNanos { }
        }
        val info = listState.layoutInfo
        val lastVisibleInfo = info.visibleItemsInfo.lastOrNull { it.index == lastIndex } ?: return
        val overshoot = lastVisibleInfo.offset + lastVisibleInfo.size + info.afterContentPadding - info.viewportEndOffset
        if (overshoot > 0) listState.scrollBy(overshoot.toFloat())
    }

    // Observe the real viewport: drag up pauses follow, reaching the bottom resumes it.
    val dragging by listState.interactionSource.collectIsDraggedAsState()
    LaunchedEffect(listState, dragging, session?.generation) {
        snapshotFlow {
            val info = listState.layoutInfo
            val lastIndex = info.totalItemsCount - 1
            val last = info.visibleItemsInfo.lastOrNull()
            val distance = when {
                lastIndex < 0 -> 0
                last == null || last.index != lastIndex -> Int.MAX_VALUE
                else -> (last.offset + last.size + info.afterContentPadding - info.viewportEndOffset).coerceAtLeast(0)
            }
            val firstIndex = info.visibleItemsInfo.firstOrNull()?.index ?: -1
            Triple(distance, firstIndex, info.visibleItemsInfo.size)
        }.collect { (distance, firstIndex, _) ->
            val thresholdPx = with(density) { 80.dp.toPx() }
            val atBottom = distance <= thresholdPx
            if (atBottom) {
                followBottom = true
                showBackToBottom = false
            } else if (dragging || !followBottom) {
                if (dragging) followBottom = false
                showBackToBottom = !followBottom
            }
        }
    }

    LaunchedEffect(chat.busy, session?.generation) {
        if (chat.busy) {
            followBottom = true
            showBackToBottom = false
            alignLastEnd()
        }
    }

    // Frame-coalesced follow: conflate streaming updates and align once per frame.
    LaunchedEffect(listState, followBottom, dragging, drawerOpen, session?.generation) {
        if (!followBottom || dragging || drawerOpen) return@LaunchedEffect
        snapshotFlow {
            val entries = chatState.value.entries
            val last = entries.lastOrNull()
            val version = when (last) {
                is com.xgrass.chat.domain.AssistantEntry ->
                    "${last.id}:${last.text.length}:${last.thinking.length}:${last.tools.size}:${last.tools.sumOf { it.content.length }}:${last.taskCards.size}:${last.processPending}"
                else -> last?.id
            }
            val layout = listState.layoutInfo
            Triple(entries.size, version, layout.viewportEndOffset to layout.visibleItemsInfo.lastOrNull()?.size)
        }.conflate().collect {
            withFrameNanos { }
            alignLastEnd()
        }
    }

    // Auto-prefetch when the reader is within two message viewports of the
    // loaded top. Stops on no-more/error; retry stays explicit.
    val measuredHeights = remember(session?.generation) { LinkedHashMap<String, Int>() }
    LaunchedEffect(listState, chat.hasMore, chat.loadingOlder, chat.historyError, chat.beforeSeq, chat.entries.size, drawerOpen) {
        if (drawerOpen || !chat.hasMore || chat.loadingOlder || chat.historyError != null || chat.beforeSeq == null) return@LaunchedEffect
        snapshotFlow {
            val info = listState.layoutInfo
            val entries = chatState.value.entries
            var visibleSum = 0
            for (item in info.visibleItemsInfo) {
                visibleSum += item.size
                entries.getOrNull(item.index)?.id?.let { key ->
                    measuredHeights[key] = item.size
                    if (measuredHeights.size > 320) measuredHeights.remove(measuredHeights.keys.first())
                }
            }
            val first = info.visibleItemsInfo.firstOrNull()
            val firstIndex = first?.index ?: 0
            val viewport = (info.viewportEndOffset - info.viewportStartOffset).coerceAtLeast(1)
            val average = if (measuredHeights.isNotEmpty()) measuredHeights.values.average().toFloat()
            else if (info.visibleItemsInfo.isNotEmpty()) visibleSum.toFloat() / info.visibleItemsInfo.size
            else viewport / 4f
            val offsetAbove = if (first != null) (info.viewportStartOffset - first.offset).coerceAtLeast(0) else 0
            val remaining = firstIndex * average + offsetAbove
            remaining < viewport * 2f
        }.distinctUntilChanged().collect { withinBuffer ->
            if (withinBuffer && chatState.value.hasMore && !chatState.value.loadingOlder && chatState.value.historyError == null) {
                container.chatController.loadOlder()
            }
        }
    }

    var pickingFor by remember(session?.generation) { mutableStateOf<Long?>(null) }
    fun ingest(uris: List<Uri>) {
        val generation = pickingFor ?: return
        pickingFor = null
        if (uris.isEmpty() || generation != chat.streamGeneration) return
        scope.launch {
            attachError = null
            for (uri in uris) {
                val current = container.chatController.stateFlow.value
                if (current.streamGeneration != generation) return@launch
                if (current.draftAttachments.size >= 8) {
                    attachError = L("最多添加 8 个附件", "Up to 8 attachments")
                    break
                }
                val result = withContext(Dispatchers.IO) { readAttachment(context, uri) }
                result.onSuccess { container.chatController.addAttachment(it, generation) }
                    .onFailure { attachError = it.message ?: L("读取附件失败", "Unable to read attachment") }
            }
        }
    }
    val pickFiles = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments(), ::ingest)
    val pickMedia = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(8), ::ingest)
    var cameraFile by remember { mutableStateOf<File?>(null) }
    val takePicture = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { ok ->
        val file = cameraFile
        cameraFile = null
        if (ok && file != null && file.exists()) ingest(listOf(FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", file)))
    }
    val cameraPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (!granted) {
            attachError = L("未授予相机权限", "Camera permission denied")
            return@rememberLauncherForActivityResult
        }
        val dir = File(context.cacheDir, "camera").apply { mkdirs() }
        val file = File(dir, "capture-${System.currentTimeMillis()}.jpg")
        cameraFile = file
        pickingFor = chat.streamGeneration
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", file)
        takePicture.launch(uri)
    }
    fun launchCamera() {
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
            cameraPermission.launch(Manifest.permission.CAMERA)
            // already granted: the callback still runs? RequestPermission with granted still invokes callback.
        } else {
            cameraPermission.launch(Manifest.permission.CAMERA)
        }
    }
    val (recording, toggleVoice) = rememberVoiceInput(
        generation = chat.streamGeneration,
        enabled = focused && chat.approvals.isEmpty() && chat.questions.isEmpty() && chat.planReviews.isEmpty(),
        onText = { container.chatController.updateDraft(it, chat.streamGeneration) },
        onError = { attachError = it },
    )

    ChatDrawer(
        modifier = modifier,
        open = drawerOpen,
        container = container,
        session = session,
        chat = chat,
        onOpen = onOpenDrawer,
        onDismiss = onCloseDrawer,
        onOpenConnection = onOpenConnection,
        onOpenApps = onOpenApps,
        onOpenSettings = onOpenSettings,
        onOpenTask = onOpenTask,
    ) {
        Column(
            Modifier
                .fillMaxSize()
                .pointerInput(Unit) {
                    detectTapGestures(onTap = { focusManager.clearFocus(); keyboard?.hide() })
                }
                .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))
                .imePadding()
                .navigationBarsPadding(),
        ) {
            ChatTopBar(session, chat, onOpenDrawer)

            // ---------------------------------------------------------- transcript
            Box(Modifier.weight(1f).fillMaxWidth()) {
                val historyError = chat.historyError
                if (chat.awaitingSessionData) {
                    LoadingChatState()
                } else if (chat.entries.isEmpty()) {
                    EmptyChatState()
                } else {
                    CompositionLocalProvider(LocalChatCodeBlockState provides codeBlockState) {
                        ChatTimeline(
                            entries = chat.entries,
                            chat = chat,
                            listState = listState,
                            onOpenTask = onOpenTask,
                            onOpenPreview = onOpenPreview,
                            onOpenApp = { key -> container.appsController.openApp(key) },
                            onQuote = { container.chatController.addQuote(it) },
                        )
                    }
                    Row(
                        Modifier.align(Alignment.BottomCenter).padding(bottom = 12.dp),
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (jumpItems.size >= 2) {
                            Box(
                                Modifier.size(44.dp).shadow(3.dp, CircleShape, clip = false)
                                    .background(c.surface, CircleShape)
                                    .border(UiRadius.hairline, c.borderStrong, CircleShape)
                                    .clickable { showJump = true },
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(
                                    Icons.Outlined.FormatListBulleted,
                                    contentDescription = L("跳到轮次", "Jump to turn"),
                                    tint = c.secondary,
                                    modifier = Modifier.size(20.dp),
                                )
                            }
                        }
                        if (showBackToBottom) {
                            Box(
                                Modifier.size(44.dp)
                                    .shadow(3.dp, CircleShape, clip = false)
                                    .background(c.surface, CircleShape)
                                    .border(UiRadius.hairline, c.borderStrong, CircleShape)
                                    .clickable {
                                        followBottom = true
                                        showBackToBottom = false
                                        scope.launch { alignLastEnd() }
                                    },
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(
                                    Icons.Outlined.ArrowDownward,
                                    contentDescription = L("回到底部", "Back to bottom"),
                                    tint = c.secondary,
                                    modifier = Modifier.size(20.dp),
                                )
                            }
                        }
                    }
                    if (showJump) {
                        JumpToTurnSheet(
                            items = jumpItems,
                            onPick = { id ->
                                showJump = false
                                followBottom = false
                                val index = chat.entries.indexOfFirst { it.id == id }
                                if (index >= 0) scope.launch { listState.scrollToItem(index) }
                            },
                            onDismiss = { showJump = false },
                        )
                    }
                }
                if (historyError != null) {
                    Row(
                        Modifier.align(Alignment.TopCenter).fillMaxWidth()
                            .padding(horizontal = 16.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Box(Modifier.weight(1f)) {
                            ErrorBanner(historyError)
                        }
                        Text(
                            L("重试", "Retry"),
                            color = c.blue,
                            style = XType.caption(),
                            modifier = Modifier.clickable { container.chatController.retryHistory() }
                                .padding(horizontal = 10.dp, vertical = 8.dp),
                        )
                    }
                }
            }

            chat.notice?.let { message ->
                Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp).background(c.bgSoft).padding(start = 14.dp),
                    verticalAlignment = Alignment.CenterVertically) {
                    Text(message, modifier = Modifier.weight(1f), color = c.secondary, style = XType.caption(LocalXFontScale.current))
                    XInlineIconButton(Icons.Outlined.Close, L("关闭", "Close"), { container.chatController.setNotice(null) }, iconSize = 16.dp)
                }
            }

            // ----------------------------------------------------- composer/overlay
            val approval = chat.approvals.firstOrNull()
            val question = chat.questions.firstOrNull()
            val planReview = chat.planReviews.firstOrNull()
            if (!chat.awaitingSessionData) Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                Column(Modifier.widthIn(max = UiMetrics.composerMaxWidth.dp).fillMaxWidth()) {
                    (chat.submitError ?: attachError)?.let { message ->
                        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp)
                            .background(c.red.copy(alpha = 0.08f), RoundedCornerShape(UiRadius.sm)).padding(start = 14.dp),
                            verticalAlignment = Alignment.CenterVertically) {
                            Text(message, color = c.red, style = XType.caption(LocalXFontScale.current),
                                maxLines = 3, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                            XInlineIconButton(Icons.Outlined.Close, L("关闭", "Close"), {
                                container.chatController.clearSubmitError()
                                attachError = null
                            }, iconSize = 16.dp)
                        }
                    }
                    when {
                        approval != null -> {
                            Box(Modifier.padding(horizontal = 12.dp)) {
                                ApprovalCardView(
                                    ask = approval,
                                    onAnswer = { allowed, always ->
                                        container.chatController.answerApproval(approval.requestId, allowed, always)
                                    },
                                    busy = false,
                                )
                            }
                        }
                        question != null -> {
                            Box(Modifier.padding(horizontal = 12.dp)) {
                                QuestionCardView(
                                    ask = question,
                                    onSubmit = { answers -> container.chatController.answerQuestion(question.requestId, answers) },
                                    onCancel = { container.chatController.cancelQuestion(question.requestId) },
                                    busy = false,
                                )
                            }
                        }
                        planReview != null -> {
                            Box(Modifier.padding(horizontal = 12.dp)) {
                                PlanReviewCardView(
                                    ask = planReview,
                                    onAnswer = { approved, feedback ->
                                        container.chatController.answerPlanReview(planReview.requestId, approved, feedback)
                                    },
                                    busy = false,
                                )
                            }
                        }
                        else -> ChatComposer(
                            chat = chat,
                            container = container,
                            recording = recording,
                            onPickFiles = { pickingFor = chat.streamGeneration; pickFiles.launch(arrayOf("*/*")) },
                            onPickMedia = {
                                pickingFor = chat.streamGeneration
                                pickMedia.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo))
                            },
                            onPickCamera = { launchCamera() },
                            onSpeech = { attachError = null; toggleVoice() },
                            onOpenPreview = onOpenPreview,
                        )
                    }
                }
            }
        }
    }
}

private const val MAX_ATTACHMENT_BYTES = 20 * 1024 * 1024

private fun readAttachment(context: Context, uri: Uri): Result<PendingAttachment> {
    return runCatching {
        var name = ""
        var size = -1L
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { cursor ->
            if (cursor.moveToFirst()) {
                val nameIdx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (nameIdx >= 0) name = cursor.getString(nameIdx) ?: ""
                val sizeIdx = cursor.getColumnIndex(OpenableColumns.SIZE)
                if (sizeIdx >= 0 && !cursor.isNull(sizeIdx)) size = cursor.getLong(sizeIdx)
            }
        }
        if (name.isBlank()) name = uri.lastPathSegment?.substringAfterLast('/') ?: "附件"
        if (size > MAX_ATTACHMENT_BYTES) throw IllegalArgumentException("附件过大：$name 超过 20 MB")
        val bytes = context.contentResolver.openInputStream(uri)?.use { input ->
            val out = java.io.ByteArrayOutputStream()
            val buffer = ByteArray(16 * 1024)
            var total = 0
            while (true) {
                val read = input.read(buffer)
                if (read < 0) break
                total += read
                if (total > MAX_ATTACHMENT_BYTES) throw IllegalArgumentException("附件过大：$name 超过 20 MB")
                out.write(buffer, 0, read)
            }
            out.toByteArray()
        } ?: throw IllegalArgumentException("无法读取文件：$name")
        val mime = context.contentResolver.getType(uri)
        PendingAttachment(name = name, bytes = bytes, mime = mime, uri = uri.toString())
    }
}

@Composable
private fun JumpToTurnSheet(
    items: List<com.xgrass.chat.domain.TurnJumpItem>,
    onPick: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = false)
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState, containerColor = c.surface) {
        Column(Modifier.fillMaxWidth().padding(bottom = 24.dp)) {
            Text(
                if (en) "Jump to turn" else "跳到轮次",
                color = c.text,
                style = XType.title16(),
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            )
            items.forEach { item ->
                Column(
                    Modifier.fillMaxWidth().clickable { onPick(item.id) }
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                ) {
                    Text(if (en) "Turn ${item.index}" else "轮次 ${item.index}", color = c.text, fontWeight = FontWeight.SemiBold)
                    if (item.preview.isNotBlank()) {
                        Text(item.preview, color = c.secondary, style = XType.caption(), maxLines = 2, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}
