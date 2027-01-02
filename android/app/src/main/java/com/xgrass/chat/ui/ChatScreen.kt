@file:OptIn(
    androidx.compose.foundation.layout.ExperimentalLayoutApi::class,
    androidx.compose.foundation.ExperimentalFoundationApi::class,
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
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.layout.LazyLayoutCacheWindow
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.PendingAttachment
import com.xgrass.chat.data.PreviewSource
import com.xgrass.chat.domain.CitationSheetRequest
import com.xgrass.chat.ui.components.ApprovalCardView
import com.xgrass.chat.ui.components.ChatComposer
import com.xgrass.chat.ui.components.ChatDrawer
import com.xgrass.chat.ui.components.ChatCodeBlockState
import com.xgrass.chat.ui.components.ChatTimeline
import com.xgrass.chat.ui.components.CitationBottomSheet
import com.xgrass.chat.ui.components.LocalChatCodeBlockState
import com.xgrass.chat.ui.components.MarkdownRenderCache
import com.xgrass.chat.ui.components.BackToBottomButton
import com.xgrass.chat.ui.components.ChatTopBar
import com.xgrass.chat.ui.components.ChatSurface
import com.xgrass.chat.ui.components.ChatViewport
import com.xgrass.chat.ui.components.chatSurface
import com.xgrass.chat.ui.components.EmptyChatState
import com.xgrass.chat.ui.components.LoadingChatState
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.PlanReviewCardView
import com.xgrass.chat.ui.components.QuestionCardView
import com.xgrass.chat.ui.components.XInlineIconButton
import com.xgrass.chat.ui.components.rememberChatFollowController
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
@Composable
fun ChatScreen(
    container: AppContainer,
    modifier: Modifier = Modifier,
    focused: Boolean = true,
    drawerOpen: Boolean = false,
    drawerSwipeEnabled: Boolean = true,
    onOpenDrawer: () -> Unit = {},
    onCloseDrawer: () -> Unit = {},
    onOpenConnection: () -> Unit,
    onOpenSettings: () -> Unit,
    onOpenApps: () -> Unit,
    onOpenTask: (Int) -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
    onOpenLiveAssist: () -> Unit = {},
    onOpenVoiceCall: () -> Unit = {},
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
    val voiceCall by container.voiceCall.state.collectAsState()
    val account by container.connections.account.collectAsState()
    // Render cache covers the previous, current and next message viewport (three screens).
    val listState = androidx.compose.runtime.key(chat.streamGeneration) {
        rememberLazyListState(cacheWindow = LazyLayoutCacheWindow(aheadFraction = 1f, behindFraction = 1f))
    }
    val density = LocalDensity.current
    val configuration = LocalConfiguration.current
    val latestChat = rememberUpdatedState(chat)
    var drawerDragging by remember { mutableStateOf(false) }
    var selectingMessage by remember { mutableStateOf(false) }
    val drawerActive = drawerOpen || drawerDragging
    val follow = rememberChatFollowController(
        listState = listState,
        entries = chat.entries,
        generation = chat.streamGeneration,
        drawerActive = drawerActive,
    )
    val defaultCollapsed by container.settingsRepository.codeBlockCollapsed.collectAsState()
    val codeBlockState = remember(session?.generation) { ChatCodeBlockState() }
    var citationSheet by remember(session?.generation) { mutableStateOf<CitationSheetRequest?>(null) }
    LaunchedEffect(chat.entries, citationSheet) {
        val active = citationSheet
        if (active != null && chat.entries.none { it.id == active.answerId }) citationSheet = null
    }
    LaunchedEffect(defaultCollapsed) { codeBlockState.defaultCollapsed = defaultCollapsed }
    DisposableEffect(session?.generation) {
        MarkdownRenderCache.clear()
        onDispose { MarkdownRenderCache.clear() }
    }

    var attachError by remember(session?.generation) { mutableStateOf<String?>(null) }
    var composerOverlayHeightPx by remember { mutableStateOf(0) }
    var headerOverlayHeightPx by remember { mutableStateOf(0) }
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

    // Auto-prefetch when the reader is within two message viewports of the
    // loaded top. Heights are tracked by laid-out item key; failures gate the
    // same cursor until the reader leaves and re-enters the zone.
    val latestDrawerActive = rememberUpdatedState(drawerActive)
    val prefetchDrawer = remember { derivedStateOf { latestDrawerActive.value } }
    val prefetchCursor = remember { derivedStateOf { latestChat.value.beforeSeq } }
    val heightTrackerKey = density.fontScale to (LocalXFontScale.current to configuration.screenWidthDp)
    val heightTracker = remember(session?.generation, heightTrackerKey) { TimelineHeightTracker() }
    val prefetchGate = remember(session?.generation, heightTracker) { ChatPrefetchGate() }
    LaunchedEffect(listState, chat.streamGeneration, heightTracker) {
        snapshotFlow {
            val info = listState.layoutInfo
            val first = info.visibleItemsInfo.firstOrNull()
            PrefetchFrame(
                firstIndex = first?.index ?: 0,
                offsetAbove = if (first != null) (info.viewportStartOffset - first.offset).coerceAtLeast(0) else 0,
                viewport = (info.viewportEndOffset - info.viewportStartOffset).coerceAtLeast(1),
                visible = info.visibleItemsInfo.map { it.key as? String to it.size },
                cursor = prefetchCursor.value,
                drawerActive = prefetchDrawer.value,
            )
        }.map { frame ->
            // Mutate the height cache only after the snapshot read block.
            var visibleSum = 0
            for ((key, size) in frame.visible) {
                visibleSum += size
                heightTracker.record(key, size)
            }
            val average = heightTracker.averageOrNull()
                ?: if (frame.visible.isNotEmpty()) visibleSum.toFloat() / frame.visible.size
                else frame.viewport / 4f
            val remaining = frame.firstIndex * average + frame.offsetAbove
            PrefetchSignal(
                withinZone = remaining < frame.viewport * 2f,
                cursor = frame.cursor,
                drawerActive = frame.drawerActive,
            )
        }.distinctUntilChanged().collect { signal ->
            val current = latestChat.value
            val enabled = !signal.drawerActive && !latestDrawerActive.value &&
                current.streamGeneration == chat.streamGeneration &&
                current.hasMore && !current.loadingOlder && current.historyError == null &&
                current.beforeSeq != null
            if (prefetchGate.shouldRequest(signal.withinZone, current.beforeSeq, enabled)) {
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
        enabled = focused && !voiceCall.active && chat.approvals.isEmpty() && chat.questions.isEmpty() && chat.planReviews.isEmpty(),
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
        onDragActiveChange = { drawerDragging = it },
        swipeEnabled = drawerSwipeEnabled && !selectingMessage,
    ) {
        Column(
            Modifier
                .fillMaxSize()
                .pointerInput(Unit) {
                    detectTapGestures(onTap = { focusManager.clearFocus(); keyboard?.hide() })
                }
                .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))
                .imePadding(),
        ) {
            ChatViewport(Modifier.weight(1f).fillMaxWidth(), chat.entries.isNotEmpty() && !chat.awaitingSessionData) {
                val reserve = with(density) { composerOverlayHeightPx.toDp() }
                val headerOverlayDp = with(density) { headerOverlayHeightPx.toDp() }
                val historyError = chat.historyError
                if (chat.awaitingSessionData) {
                    LoadingChatState(topReserve = headerOverlayDp, bottomReserve = reserve)
                } else if (chat.entries.isEmpty()) {
                    EmptyChatState(topReserve = headerOverlayDp, bottomReserve = reserve)
                } else {
                    CompositionLocalProvider(LocalChatCodeBlockState provides codeBlockState) {
                        ChatTimeline(
                            entries = chat.entries,
                            todos = chat.todos,
                            listState = listState,
                            onOpenTask = onOpenTask,
                            onOpenPreview = onOpenPreview,
                            onOpenApp = { key -> container.appsController.openApp(key) },
                            onQuote = { container.chatController.addQuote(it) },
                            onSpeak = { container.chatController.speakReply(it) },
                            onOpenCitation = { citationSheet = it },
                            onSelectingChange = { selectingMessage = it },
                            topReserve = headerOverlayDp,
                            bottomReserve = reserve,
                        )
                    }
                }
                if (historyError != null) {
                    Row(
                        Modifier.align(Alignment.TopCenter).fillMaxWidth()
                            .padding(top = headerOverlayDp)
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

                val approval = chat.approvals.firstOrNull()
                val question = chat.questions.firstOrNull()
                val planReview = chat.planReviews.firstOrNull()
                Column(
                    Modifier
                        .align(Alignment.BottomCenter)
                        .fillMaxWidth()
                        .onSizeChanged { composerOverlayHeightPx = it.height }
                        .chatSurface(ChatSurface.Footer)
                        .navigationBarsPadding(),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Spacer(Modifier.height(UiMetrics.headerVeilPad.dp))
                    if (voiceCall.active) {
                        Row(
                            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp)
                                .background(c.blueSoft, RoundedCornerShape(UiRadius.sm))
                                .clickable { onOpenVoiceCall() }
                                .padding(horizontal = 14.dp, vertical = 10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                L("语音通话进行中 · 点按返回", "Voice call in progress · tap to return"),
                                modifier = Modifier.weight(1f),
                                color = c.blue,
                                style = XType.caption(LocalXFontScale.current),
                            )
                        }
                    }
                    chat.notice?.let { message ->
                        Row(
                            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp)
                                .background(c.bgSoft.copy(alpha = 0.92f), RoundedCornerShape(UiRadius.sm))
                                .padding(start = 14.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(message, modifier = Modifier.weight(1f), color = c.secondary, style = XType.caption(LocalXFontScale.current))
                            XInlineIconButton(Icons.Outlined.Close, L("关闭", "Close"), { container.chatController.setNotice(null) }, iconSize = 16.dp)
                        }
                    }
                    if (!chat.awaitingSessionData) {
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
                                    onOpenLiveAssist = onOpenLiveAssist,
                                    onOpenVoiceCall = onOpenVoiceCall,
                                    onOpenPreview = onOpenPreview,
                                    onSend = {
                                        val sent = container.chatController.sendCurrentDraft()
                                        if (sent) follow.requestBackToBottom()
                                        sent
                                    },
                                )
                            }
                        }
                    }
                }
                Column(
                    Modifier
                        .align(Alignment.TopCenter)
                        .fillMaxWidth()
                        .onSizeChanged { headerOverlayHeightPx = it.height }
                        .chatSurface(ChatSurface.Header),
                ) {
                    ChatTopBar(session, chat, onOpenDrawer, account.user?.email)
                }
                if (follow.showBackToBottom && chat.entries.isNotEmpty() && !chat.awaitingSessionData) {
                    BackToBottomButton(
                        onClick = { follow.requestBackToBottom() },
                        modifier = Modifier
                            .align(Alignment.BottomEnd)
                            .padding(
                                end = UiMetrics.readingGutter.dp,
                                bottom = reserve + UiMetrics.transcriptBottomGap.dp,
                            )
                            .zIndex(8f),
                    )
                }
            }
        }
    }
    citationSheet?.let { request ->
        CitationBottomSheet(
            request = request,
            onDismiss = { citationSheet = null },
            loadKbPage = container.taskRepository::loadKbPage,
        )
    }
}

private data class PrefetchFrame(
    val firstIndex: Int,
    val offsetAbove: Int,
    val viewport: Int,
    val visible: List<Pair<String?, Int>>,
    val cursor: Int?,
    val drawerActive: Boolean,
)

private data class PrefetchSignal(
    val withinZone: Boolean,
    val cursor: Int?,
    val drawerActive: Boolean,
)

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
