package com.xgrass.chat.ui.components

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.spring
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Checklist
import androidx.compose.material.icons.outlined.GridView
import androidx.compose.material.icons.outlined.MonitorHeart
import androidx.compose.material.icons.outlined.ArrowDownward
import androidx.compose.material.icons.outlined.BarChart
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material.icons.outlined.VerticalSplit
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.changedToUpIgnoreConsumed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.graphics.vector.ImageVector
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.data.TaskListPage
import com.xgrass.chat.domain.ChatState
import com.xgrass.chat.ui.BrandMark
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.XColors
import com.xgrass.chat.ui.LocalXFontScale
import com.xgrass.chat.ui.DrawerSwipePolicy
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.XType

enum class StatusTone { Ok, Progress, Warn, Danger, Idle }

internal data class ConnectionChromeIdentity(
    val primary: String,
    val secondary: String,
    val secondaryIsStatus: Boolean,
)

internal fun connectionChromeIdentity(
    email: String?,
    deviceLabel: String?,
    route: String,
    @Suppress("UNUSED_PARAMETER") connected: Boolean,
): ConnectionChromeIdentity {
    val mail = email?.trim()?.takeIf { it.isNotEmpty() }
    val device = deviceLabel?.trim()?.takeIf { it.isNotEmpty() }
    val method = route.trim().takeIf { it.isNotEmpty() }.orEmpty()
    if (device != null) return ConnectionChromeIdentity(device, method, method.isNotEmpty())
    if (mail != null) return ConnectionChromeIdentity(mail, method, method.isNotEmpty())
    return ConnectionChromeIdentity(method, "", false)
}

internal fun connectionRouteLabel(source: String?, en: Boolean): String = when (source) {
    "embedded", "sidecar" -> if (en) "Local" else "本机"
    "relay", "claimed-relay" -> if (en) "Relay" else "中继"
    "manual", "account-manual" -> if (en) "Direct" else "手填"
    else -> if (en) "LAN" else "局域网"
}

internal fun connectionStreamCopy(streamStatus: String, en: Boolean): String = when (streamStatus) {
    "open" -> if (en) "Connected" else "已连接"
    "connecting", "reconnecting" -> if (en) "Connecting" else "连接中"
    else -> if (en) "Disconnected" else "已断开"
}

internal data class ConnectionChipColors(val background: Color, val content: Color, val border: Color)

internal fun connectionChipColors(streamStatus: String, c: XColors): ConnectionChipColors = when (streamStatus) {
    "open" -> ConnectionChipColors(c.green, c.primaryForeground, Color.Transparent)
    "connecting" -> ConnectionChipColors(c.blue, c.primaryForeground, Color.Transparent)
    "reconnecting", "unauthorized", "forbidden" -> ConnectionChipColors(c.red, c.onDanger, Color.Transparent)
    else -> ConnectionChipColors(c.bgSoft, c.secondary, c.border)
}

@Composable
fun StatusDot(tone: StatusTone, size: Int = 6) {
    val c = LocalXColors.current
    val color = when (tone) {
        StatusTone.Ok -> c.green
        StatusTone.Progress -> c.blue
        StatusTone.Warn -> c.amber
        StatusTone.Danger -> c.red
        StatusTone.Idle -> c.tertiary
    }
    Box(Modifier.size(size.dp).background(color, CircleShape))
}

@Composable
fun ChatTopBar(
    session: SessionInfo?,
    chat: ChatState,
    onOpenDrawer: () -> Unit,
    accountEmail: String? = null,
) {
    val c = LocalXColors.current
    val scale = LocalXFontScale.current
    val en = LocalAppLocale.current == "en"
    val route = connectionRouteLabel(session?.source, en)
    val connected = session != null
    val identity = connectionChromeIdentity(accountEmail, session?.label, route, connected)
    val chip = connectionChipColors(chat.streamStatus, c)
    val liveCopy = connectionStreamCopy(chat.streamStatus, en)
    val stats = chat.stats
    var showUsage by rememberSaveable(session?.generation) { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth().statusBarsPadding()) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = UiMetrics.headerHeight.dp).padding(start = 12.dp, top = 8.dp, end = 12.dp, bottom = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.width(64.dp)) {
                XInlineIconButton(Icons.Outlined.VerticalSplit, if (en) "Menu" else "菜单", onOpenDrawer,
                    visualSize = 44.dp, iconSize = 20.dp, tint = c.text, touchSize = 48.dp)
            }
            Column(
                Modifier.weight(1f).clearAndSetSemantics {
                    heading()
                    contentDescription = listOf(identity.primary, identity.secondary, liveCopy)
                        .filter { it.isNotEmpty() }.joinToString(", ")
                },
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(3.dp, Alignment.CenterVertically),
            ) {
                Text(
                    identity.primary,
                    color = c.text,
                    style = XType.base(minOf(17 * scale, 28f), 1f, FontWeight.Medium),
                    maxLines = 1,
                    overflow = TextOverflow.MiddleEllipsis,
                )
                if (identity.secondary.isNotEmpty()) {
                    Text(
                        identity.secondary,
                        color = if (identity.secondaryIsStatus) chip.content else c.tertiary,
                        style = XType.base(minOf(11 * scale, 16f), 1f, if (identity.secondaryIsStatus) FontWeight.Medium else FontWeight.Normal),
                        maxLines = 1,
                        modifier = if (identity.secondaryIsStatus) {
                            Modifier
                                .background(chip.background, RoundedCornerShape(UiRadius.pill))
                                .border(UiRadius.hairline, chip.border, RoundedCornerShape(UiRadius.pill))
                                .padding(horizontal = 7.dp, vertical = 2.dp)
                        } else Modifier,
                    )
                }
            }
            Box(Modifier.width(64.dp), contentAlignment = Alignment.CenterEnd) {
                if (stats.hasData) {
                    val percent = stats.contextPercent
                    val label = if (en) "Session usage" else "会话用量"
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(role = Role.Button) { showUsage = true }
                            .clearAndSetSemantics { contentDescription = if (percent == null) label else "$label, $percent%" },
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.End,
                    ) {
                        if (percent != null) {
                            Canvas(Modifier.size(15.dp)) {
                                val stroke = Stroke(2.dp.toPx(), cap = StrokeCap.Round)
                                drawCircle(c.borderStrong, style = stroke)
                                drawArc(if (percent > 85) c.amber else c.blue, -90f, percent * 3.6f, false, style = stroke)
                            }
                            Spacer(Modifier.width(6.dp))
                            Text("$percent%", color = c.secondary, style = XType.base(minOf(12 * scale, 18f), 1.3f, FontWeight.Medium),
                                maxLines = 1, softWrap = false)
                        } else {
                            Icon(Icons.Outlined.BarChart, null, tint = c.text, modifier = Modifier.padding(horizontal = 12.dp).size(20.dp))
                        }
                    }
                }
            }
        }
        Spacer(Modifier.height(UiMetrics.headerVeilPad.dp))
    }
    if (showUsage && stats.hasData) UsageSheet(stats.metrics, stats) { showUsage = false }
}

@Composable
fun BackToBottomButton(onClick: () -> Unit, modifier: Modifier = Modifier) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    Box(
        modifier
            .size(44.dp)
            .shadow(3.dp, CircleShape, clip = false)
            .background(c.surfaceStrong, CircleShape)
            .border(UiRadius.hairline, c.border, CircleShape)
            .clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            Icons.Outlined.ArrowDownward,
            contentDescription = if (en) "Back to bottom" else "回到底部",
            tint = c.secondary,
            modifier = Modifier.size(20.dp),
        )
    }
}

@Composable
fun ChatDrawer(
    modifier: Modifier,
    open: Boolean,
    container: AppContainer,
    session: SessionInfo?,
    chat: ChatState,
    onOpen: () -> Unit,
    onDismiss: () -> Unit,
    onOpenConnection: () -> Unit,
    onOpenApps: () -> Unit,
    onOpenSettings: () -> Unit,
    onOpenTask: (Int) -> Unit,
    onDragActiveChange: (Boolean) -> Unit = {},
    swipeEnabled: Boolean = true,
    content: @Composable () -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val taskScope = rememberCoroutineScope()
    var progress by remember { mutableFloatStateOf(if (open) 1f else 0f) }
    val drawerSpring = spring<Float>(dampingRatio = 0.9f, stiffness = 340f)
    var draggingDrawer by remember { mutableStateOf(false) }
    var animTarget by remember { mutableStateOf<Boolean?>(null) }
    var animJob by remember { mutableStateOf<Job?>(null) }
    fun animateDrawerTo(targetOpen: Boolean, initialVelocity: Float = 0f) {
        animJob?.cancel()
        animTarget = targetOpen
        val start = progress
        val end = if (targetOpen) 1f else 0f
        if (start == end) {
            progress = end
            return
        }
        animJob = taskScope.launch {
            animate(start, end, initialVelocity = initialVelocity, animationSpec = drawerSpring) { value, _ ->
                progress = value.coerceIn(0f, 1f)
            }
        }
    }
    LaunchedEffect(open) {
        if (draggingDrawer) return@LaunchedEffect
        // Drag settlement already started the single animation toward this target.
        if (animTarget == open && animJob?.isActive == true) return@LaunchedEffect
        animateDrawerTo(open)
    }
    LaunchedEffect(swipeEnabled) {
        if (swipeEnabled || !draggingDrawer) return@LaunchedEffect
        draggingDrawer = false
        onDragActiveChange(false)
        animateDrawerTo(open)
    }
    DisposableEffect(Unit) {
        onDispose {
            animJob?.cancel()
            onDragActiveChange(false)
        }
    }
    var taskQuery by rememberSaveable { mutableStateOf("") }
    var taskItems by remember(session?.generation) { mutableStateOf<List<TaskCard>>(emptyList()) }
    var taskHasMore by remember(session?.generation) { mutableStateOf(false) }
    var taskBeforeId by remember(session?.generation) { mutableStateOf<Int?>(null) }
    var taskTotal by remember(session?.generation) { mutableStateOf(0) }
    var taskLoading by remember(session?.generation) { mutableStateOf(session != null) }
    val paginationJob = remember(session?.generation) { mutableStateOf<Job?>(null) }
    var creatingTask by remember(session?.generation) { mutableStateOf(false) }
    val draftSync = remember(session?.generation) { DrawerDraftSync(initialLoading = session != null) }
    val latestOpenTask by rememberUpdatedState(onOpenTask)
    val taskListState = rememberLazyListState()
    DisposableEffect(session?.generation) {
        onDispose {
            paginationJob.value?.cancel()
            draftSync.cancel()
        }
    }
    fun refreshTasks() {
        val gen = session?.generation ?: return
        if (draftSync.initialLoading || draftSync.refreshJob?.isActive == true) {
            draftSync.refreshAgain = true
            return
        }
        draftSync.refreshJob = taskScope.launch {
            var attempt = 0
            do {
                draftSync.refreshAgain = false
                val fresh = try {
                    container.taskRepository.listTasks(null)
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {
                    null
                }
                if (!container.nodeManager.isCurrent(gen)) return@launch
                if (fresh == null) continue
                val current = TaskListPage(taskItems, taskHasMore, taskBeforeId, taskTotal)
                val merged = mergeRefreshedDrawerPage(current, fresh)
                var rows = merged.tasks
                for (id in draftSync.watch.uncovered(rows, fresh).take(3)) {
                    val detail = try {
                        container.taskRepository.loadDetail(id, "meta")
                    } catch (e: CancellationException) {
                        throw e
                    } catch (_: Exception) {
                        continue
                    }
                    if (!container.nodeManager.isCurrent(gen)) return@launch
                    rows = rows.map { if (it.taskId == id) mergeDrawerTaskMeta(it, detail.payload, detail.subAgentId) else it }
                }
                // Rows created or paged in while metadata loaded must survive.
                val known = rows.map { it.taskId }.toSet()
                val paged = taskItems.filter { row -> row.taskId !in known && current.tasks.none { it.taskId == row.taskId } }
                for (row in paged) rows = mergeDrawerTask(rows, row)
                val cursorMoved = taskBeforeId != current.beforeId
                val (reconciled, unconfirmed) = draftSync.watch.reconcile(rows, giveUp = attempt >= 2)
                taskItems = reconciled
                if (!cursorMoved) {
                    taskHasMore = merged.hasMore
                    taskBeforeId = merged.beforeId
                }
                taskTotal = merged.total
                if (unconfirmed) {
                    attempt++
                    draftSync.refreshAgain = true
                    delay(800L * attempt)
                }
            } while (draftSync.refreshAgain && container.nodeManager.isCurrent(gen))
        }
    }
    fun applyDraftUpdate(update: DrawerDraftUpdate?) {
        if (update == null) return
        if (update.tasks !== taskItems) taskItems = update.tasks
        if (update.refresh) refreshTasks()
    }
    fun createTask() {
        if (creatingTask) return
        val gen = session?.generation
        if (gen == null) {
            AppToast.error(newTaskFailedLabel(en))
            return
        }
        creatingTask = true
        draftSync.createJob = taskScope.launch {
            try {
                createDrawerTask(
                    create = { container.taskRepository.createBlankTask(newTaskPlaceholder(en), expectedGeneration = gen) },
                    isCurrent = { container.nodeManager.isCurrent(gen) },
                    onCreated = { created ->
                        taskQuery = ""
                        taskTotal = drawerTotalAfterCreate(taskItems, taskTotal, created)
                        taskItems = mergeDrawerTask(taskItems, created.task)
                        draftSync.watch.observe(taskItems)
                        taskListState.requestScrollToItem(0)
                        refreshTasks()
                        latestOpenTask(created.task.taskId)
                    },
                    onFailed = { AppToast.error(newTaskFailedLabel(en)) },
                )
            } finally {
                creatingTask = false
            }
        }
    }
    LaunchedEffect(session?.generation) {
        val gen = session?.generation ?: return@LaunchedEffect
        launch {
            container.taskRepository.sentMessages.collect { sent ->
                if (sent.generation == gen && container.nodeManager.isCurrent(gen)) {
                    applyDraftUpdate(draftSync.watch.onSent(taskItems, sent.taskId, sent.text))
                }
            }
        }
        container.chatController.events.collect { (eventGen, event) ->
            if (eventGen == gen && container.nodeManager.isCurrent(gen)) {
                applyDraftUpdate(draftSync.watch.onEvent(taskItems, event))
            }
        }
    }
    LaunchedEffect(open, session?.generation) {
        // Catch up on draft changes whose events were missed.
        if (open && !draftSync.watch.isEmpty) refreshTasks()
    }
    fun loadOlderTasks() {
        val before = taskBeforeId
        val gen = session?.generation
        if (gen == null || taskLoading || !taskHasMore || before == null) return
        taskLoading = true
        val job = taskScope.launch {
            try {
                val page = runCatching { container.taskRepository.listTasks(before) }.getOrNull()
                if (page != null && container.nodeManager.current()?.generation == gen) {
                    val known = taskItems.map { it.taskId }.toSet()
                    taskItems = taskItems + page.tasks.filter { it.taskId !in known }
                    draftSync.watch.observe(page.tasks)
                    taskHasMore = page.hasMore
                    taskBeforeId = page.beforeId
                    taskTotal = page.total
                }
            } finally {
                if (container.nodeManager.current()?.generation == gen) taskLoading = false
            }
        }
        paginationJob.value = job
    }
    LaunchedEffect(session?.generation) {
        val gen = session?.generation
        paginationJob.value?.cancel()
        paginationJob.value = null
        taskItems = emptyList()
        taskHasMore = false
        taskBeforeId = null
        taskTotal = 0
        if (gen == null) {
            taskLoading = false
            return@LaunchedEffect
        }
        taskLoading = true
        draftSync.initialLoading = true
        try {
            val page = runCatching { container.taskRepository.listTasks(null) }.getOrNull()
            if (page != null && container.nodeManager.current()?.generation == gen) {
                var rows = page.tasks
                for (row in taskItems) {
                    if (rows.none { it.taskId == row.taskId }) rows = mergeDrawerTask(rows, row)
                }
                taskItems = rows
                draftSync.watch.observe(rows)
                taskHasMore = page.hasMore
                taskBeforeId = page.beforeId
                taskTotal = page.total
            }
        } finally {
            draftSync.initialLoading = false
            if (container.nodeManager.current()?.generation == gen) taskLoading = false
        }
        if (draftSync.refreshAgain && container.nodeManager.isCurrent(gen)) refreshTasks()
    }
    val density = LocalDensity.current
    val imeVisible = WindowInsets.ime.getBottom(density) > 0
    BackHandler(enabled = open) {
        if (imeVisible) {
            focusManager.clearFocus()
            keyboard?.hide()
        } else {
            onDismiss()
        }
    }
    BoxWithConstraints(modifier.fillMaxSize().background(c.bg).clipToBounds()) {
        val safe = WindowInsets.safeDrawing.asPaddingValues()
        val left = safe.calculateLeftPadding(LocalLayoutDirection.current)
        val width = UiMetrics.drawerWidth(maxWidth.value, left.value).dp
        val widthPx = with(LocalDensity.current) { width.toPx() }
        fun settleFromDrag(velocity: Float) {
            val shouldOpen = UiMetrics.drawerShouldOpen(progress, velocity)
            draggingDrawer = false
            onDragActiveChange(false)
            if (shouldOpen != open) {
                if (shouldOpen) onOpen() else onDismiss()
            }
            // One settlement animation using the last valid progress and fling velocity.
            animateDrawerTo(shouldOpen, if (widthPx > 0f) velocity / widthPx else 0f)
        }
        val focus = remember { FocusRequester() }
        LaunchedEffect(open) {
            if (open && !draggingDrawer) {
                focusManager.clearFocus(force = true)
                focus.requestFocus()
            } else if (!open) {
                focusManager.clearFocus(force = true)
                keyboard?.hide()
            }
        }
        Box(
            Modifier.fillMaxSize().drawerSwipeGesture(
                widthPx = widthPx,
                enabled = swipeEnabled,
                onStart = {
                    animJob?.cancel()
                    animTarget = null
                    draggingDrawer = true
                    onDragActiveChange(true)
                },
                onDelta = { delta ->
                    if (widthPx > 0f) {
                        progress = UiMetrics.drawerDragProgress(progress, delta, widthPx)
                    }
                },
                onStop = { velocity -> settleFromDrag(velocity) },
                onCancel = {
                    if (draggingDrawer) {
                        draggingDrawer = false
                        onDragActiveChange(false)
                        animateDrawerTo(UiMetrics.drawerShouldOpen(progress, 0f))
                    }
                },
            ),
        ) {
        Column(
                Modifier.width(width).fillMaxHeight().graphicsLayer { translationX = (progress - 1f) * size.width }
                    .padding(start = left).statusBarsPadding().navigationBarsPadding()
                    .pointerInput(Unit) {
                        awaitPointerEventScope {
                            while (true) {
                                val event = awaitPointerEvent(PointerEventPass.Final)
                                val released = event.changes.firstOrNull { it.changedToUpIgnoreConsumed() } ?: continue
                                if (!released.isConsumed) {
                                    focusManager.clearFocus()
                                    keyboard?.hide()
                                }
                            }
                        }
                    }
                    .focusRequester(focus).focusable().semantics { paneTitle = if (en) "Navigation drawer" else "导航抽屉" },
            ) {
                val scale = LocalXFontScale.current
                val recentFallback = rememberFallbackTasks(
                    chat = chat,
                    enabled = taskItems.isEmpty(),
                    key = session?.generation,
                )
                val baseTasks = if (taskItems.isNotEmpty()) taskItems else recentFallback
                val summary = remember(baseTasks, taskQuery, en to taskTotal) {
                    deriveDrawerTaskSummary(baseTasks, taskQuery, en, taskTotal)
                }
                val tasks = summary.tasks
                Box(Modifier.padding(start = 10.dp, end = 10.dp, top = 8.dp)) {
                    DrawerMainAgentCard(summary.running, summary.total, en, onDismiss)
                }
                Column(Modifier.padding(start = 10.dp, end = 10.dp, top = 8.dp)) {
                    DrawerEntry(Icons.Outlined.GridView, if (en) "Apps" else "应用中心", onClick = onOpenApps)
                    DrawerNewTaskButton(en = en, creating = creatingTask, onClick = { createTask() })
                }
                if (summary.total > 0 || taskQuery.isNotBlank()) {
                    Box(Modifier.padding(start = 10.dp, end = 10.dp, top = 8.dp, bottom = 4.dp)) {
                        DrawerTaskSearch(taskQuery, en) { taskQuery = it }
                    }
                }
                Box(Modifier.weight(1f).fillMaxWidth()) {
                    LaunchedEffect(open, taskListState, taskHasMore, taskBeforeId, taskItems.size) {
                        if (!open) return@LaunchedEffect
                        snapshotFlow {
                            val info = taskListState.layoutInfo
                            val last = info.visibleItemsInfo.lastOrNull()?.index ?: -1
                            val total = info.totalItemsCount
                            total > 0 && last >= total - 2
                        }.distinctUntilChanged().collect { nearEnd ->
                            if (nearEnd) loadOlderTasks()
                        }
                    }
                    DrawerTaskListBody(
                        tasks = tasks,
                        loading = taskLoading,
                        query = taskQuery,
                        hasMore = taskHasMore && taskBeforeId != null,
                        en = en,
                        listState = taskListState,
                        onOpenTask = onOpenTask,
                    )
                }
                val account by container.connections.account.collectAsState()
                val email = account.user?.email?.takeIf { it.isNotBlank() }
                val identity = connectionChromeIdentity(email, session?.label, connectionRouteLabel(session?.source, en), session != null)
                val chip = connectionChipColors(chat.streamStatus, c)
                Box(Modifier.fillMaxWidth().height(UiRadius.hairline).background(c.border))
                Row(Modifier.fillMaxWidth().background(c.bgSoft.copy(alpha = c.bgSoft.alpha * 0.45f))
                    .padding(start = 6.dp, end = 6.dp, top = 6.dp, bottom = 8.dp),
                    verticalAlignment = Alignment.CenterVertically) {
                    Row(Modifier.weight(1f).heightIn(min = 48.dp).clip(RoundedCornerShape(UiRadius.md))
                        .clickable(role = Role.Button, onClickLabel = if (en) "Account and device" else "账号与设备", onClick = onOpenConnection)
                        .padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        if (identity.secondary.isNotEmpty()) {
                            Text(
                                identity.secondary,
                                color = chip.content,
                                style = XType.base(minOf(11 * scale, 16f), 1.2f, FontWeight.Medium),
                                maxLines = 1,
                                modifier = Modifier
                                    .background(chip.background, RoundedCornerShape(UiRadius.pill))
                                    .border(UiRadius.hairline, chip.border, RoundedCornerShape(UiRadius.pill))
                                    .padding(horizontal = 9.dp, vertical = 2.dp),
                            )
                        }
                        Text(
                            identity.primary,
                            color = c.text,
                            style = XType.base(13 * scale, 1.3f),
                            maxLines = 1,
                            overflow = TextOverflow.MiddleEllipsis,
                            modifier = Modifier.weight(1f),
                        )
                    }
                    XInlineIconButton(Icons.Outlined.Settings, if (en) "Settings" else "设置", onOpenSettings, tint = c.secondary, iconSize = 20.dp)
                }
            }
        // Transform the existing layer only: changing its constraints would reflow the transcript.
        Box(Modifier.fillMaxSize().graphicsLayer {
            val t = progress
            translationX = width.toPx() * t
            shadowElevation = 24.dp.toPx() * t
            shape = RoundedCornerShape((UiMetrics.drawerCardRadius * t).dp)
            clip = t > 0f
        }.background(c.bg).then(if (open) Modifier.clearAndSetSemantics {} else Modifier)) { content() }
        if (open) {
            val closeMenu = if (en) "Close menu" else "关闭菜单"
            Box(
                Modifier.fillMaxSize().padding(start = width)
                    .clickable(remember { MutableInteractionSource() }, null, role = Role.Button, onClick = {
                        if (UiMetrics.drawerScrimClosesDrawer(imeVisible)) onDismiss()
                        else {
                            focusManager.clearFocus()
                            keyboard?.hide()
                        }
                    })
                    .semantics { contentDescription = closeMenu },
            )
        }
        }
    }
}

private fun Modifier.drawerSwipeGesture(
    widthPx: Float,
    enabled: Boolean,
    onStart: () -> Unit,
    onDelta: (Float) -> Unit,
    onStop: (Float) -> Unit,
    onCancel: () -> Unit,
): Modifier = composed {
    val start = rememberUpdatedState(onStart)
    val delta = rememberUpdatedState(onDelta)
    val stop = rememberUpdatedState(onStop)
    val cancel = rememberUpdatedState(onCancel)
    pointerInput(widthPx, enabled) {
        if (widthPx <= 0f || !enabled) return@pointerInput
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            val velocityTracker = VelocityTracker()
            velocityTracker.addPosition(down.uptimeMillis, down.position)
            var total = Offset.Zero
            var dragging = false
            var settled = false
            val slop = viewConfiguration.touchSlop
            try {
                while (true) {
                    val event = awaitPointerEvent(PointerEventPass.Final)
                    val change = event.changes.firstOrNull { it.id == down.id } ?: break
                    if (change.changedToUpIgnoreConsumed()) {
                        if (dragging) {
                            stop.value(velocityTracker.calculateVelocity().x)
                            settled = true
                        }
                        break
                    }
                    val step = change.position - change.previousPosition
                    total += Offset(step.x, step.y)
                    if (!dragging) {
                        when (DrawerSwipePolicy.shouldClaim(total.x, total.y, slop, change.isConsumed)) {
                            null -> continue
                            false -> break
                            true -> {
                                dragging = true
                                start.value()
                                change.consume()
                                delta.value(step.x)
                                velocityTracker.addPosition(change.uptimeMillis, change.position)
                            }
                        }
                    } else {
                        change.consume()
                        delta.value(step.x)
                        velocityTracker.addPosition(change.uptimeMillis, change.position)
                    }
                }
            } finally {
                if (dragging && !settled) cancel.value()
            }
        }
    }
}

@Composable
private fun rememberFallbackTasks(chat: ChatState, enabled: Boolean, key: Any?): List<TaskCard> {
    val latest = rememberUpdatedState(chat)
    var fallback by remember(key) { mutableStateOf(if (enabled) chat.recentTasks else emptyList()) }
    // When the task first page exists, streaming entry changes must not restart this effect.
    val entriesKey: Any = if (enabled) chat.entries else Unit
    LaunchedEffect(enabled, key, entriesKey) {
        if (!enabled) {
            if (fallback.isNotEmpty()) fallback = emptyList()
            return@LaunchedEffect
        }
        val next = latest.value.recentTasks
        if (next != fallback) fallback = next
    }
    return fallback
}

@Composable
internal fun DrawerTaskListBody(
    tasks: List<TaskCard>,
    loading: Boolean,
    query: String,
    en: Boolean,
    listState: LazyListState,
    modifier: Modifier = Modifier,
    hasMore: Boolean = false,
    onOpenTask: (Int) -> Unit,
) {
    val c = LocalXColors.current
    val scale = LocalXFontScale.current
    if (!loading && tasks.isEmpty() && !hasMore) {
        val searching = query.isNotBlank()
        Column(
            modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 24.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterVertically),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Icon(if (searching) Icons.Outlined.Search else Icons.Outlined.Checklist, null,
                tint = c.tertiary, modifier = Modifier.size(24.dp))
            Text(
                if (searching) (if (en) "No matching tasks" else "没有匹配的任务")
                else (if (en) "No tasks yet" else "暂无任务"),
                color = c.secondary, style = XType.base(14 * scale, 1.4f, FontWeight.SemiBold),
                textAlign = TextAlign.Center,
            )
            if (!searching) {
                Text(
                    if (en) "Tasks you create or the main agent dispatches appear here."
                    else "你新建的任务和主智能体派发的子任务会显示在这里。",
                    color = c.secondary, style = XType.base(13 * scale, 1.45f),
                    textAlign = TextAlign.Center,
                    modifier = Modifier.widthIn(max = (220 * scale).dp),
                )
            }
        }
        return
    }
    LazyColumn(
        state = listState,
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(6.dp),
    ) {
        items(tasks, key = { it.taskId }) { task -> DrawerTask(task) { onOpenTask(task.taskId) } }
        if (loading || tasks.isEmpty()) {
            // The idle row keeps the list measurable so older pages still load.
            item {
                Box(Modifier.fillMaxWidth().heightIn(min = 48.dp), contentAlignment = Alignment.Center) {
                    if (loading) {
                        CircularProgressIndicator(
                            Modifier.size(20.dp).semantics {
                                contentDescription = if (en) "Loading more tasks" else "正在加载任务"
                            },
                            color = c.secondary,
                            strokeWidth = 2.dp,
                        )
                    } else {
                        Text(
                            if (query.isNotBlank()) (if (en) "No matching tasks" else "没有匹配的任务")
                            else (if (en) "No tasks yet" else "暂无任务"),
                            color = c.secondary, style = XType.base(14 * scale, 1.4f, FontWeight.SemiBold),
                        )
                    }
                }
            }
        }
    }
}

/** Per-connection bookkeeping for creating drafts and following them once started. */
private class DrawerDraftSync(var initialLoading: Boolean) {
    val watch = DrawerDraftWatch()
    var refreshAgain = false
    var createJob: Job? = null
    var refreshJob: Job? = null

    fun cancel() {
        createJob?.cancel()
        refreshJob?.cancel()
    }
}

@Composable
internal fun DrawerNewTaskButton(en: Boolean, creating: Boolean, onClick: () -> Unit) {
    DrawerEntry(
        Icons.Outlined.Add, newTaskLabel(en),
        busy = creating,
        busyLabel = if (en) "Creating task" else "正在新建任务",
        onClick = onClick,
    )
}

@Composable
private fun DrawerTaskSearch(query: String, en: Boolean, onChange: (String) -> Unit) {
    val c = LocalXColors.current
    val scale = LocalXFontScale.current
    val shape = RoundedCornerShape(UiRadius.md)
    val fieldStyle = XType.base(14 * scale, 1.3f)
    Row(
        Modifier.fillMaxWidth().height(48.dp)
            .border(1.dp, c.borderStrong, shape)
            .background(c.surface, shape)
            .padding(horizontal = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(Icons.Outlined.Search, contentDescription = null, tint = c.tertiary, modifier = Modifier.size(16.dp))
        Box(Modifier.weight(1f).fillMaxHeight(), contentAlignment = Alignment.CenterStart) {
            if (query.isEmpty()) {
                Text(if (en) "Search tasks…" else "搜索任务…", color = c.tertiary, style = fieldStyle)
            }
            BasicTextField(
                value = query,
                onValueChange = onChange,
                singleLine = true,
                textStyle = fieldStyle.copy(color = c.text),
                cursorBrush = SolidColor(c.primary),
                modifier = Modifier.fillMaxWidth()
                    .semantics { contentDescription = if (en) "Search tasks" else "搜索任务" },
            )
        }
        if (query.isNotEmpty()) {
            XInlineIconButton(
                icon = Icons.Outlined.Close,
                contentDescription = if (en) "Clear search" else "清空搜索",
                onClick = { onChange("") },
                iconSize = 14.dp,
                visualSize = 40.dp,
                tint = c.tertiary,
            )
        }
    }
}

/** Brand card for the main-agent conversation, with the task count pill. */
@Composable
private fun DrawerMainAgentCard(running: Int, total: Int, en: Boolean, onClick: () -> Unit) {
    val c = LocalXColors.current
    val scale = LocalXFontScale.current
    val shape = RoundedCornerShape(UiRadius.lg)
    val summary = drawerSummaryLabel(running, total, en)
    // The drawer only opens over the main conversation, so this card is always current.
    Row(
        Modifier.fillMaxWidth().heightIn(min = 60.dp).clip(shape)
            .background(c.blueSoft, shape)
            .border(1.dp, c.blueBorder, shape)
            .clickable(role = Role.Button, onClick = onClick)
            .clearAndSetSemantics {
                role = Role.Button
                selected = true
                contentDescription = if (en) "Xgrass · Show main-agent conversation" else "Xgrass · 显示主智能体对话"
                if (total > 0) stateDescription = summary
            }
            .padding(10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        BrandMark(36.dp)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text("Xgrass", color = c.text, style = XType.base(16 * scale, 1.3f, FontWeight.SemiBold),
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(if (en) "Main agent" else "主智能体", color = c.secondary, style = XType.base(13 * scale, 1.3f),
                maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (total > 0) {
            val tint = if (running > 0) c.primaryForeground else c.blueStrong
            Row(
                Modifier.background(if (running > 0) c.blueStrong else c.surface, RoundedCornerShape(UiRadius.pill))
                    .padding(horizontal = 8.dp, vertical = 3.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                Icon(if (running > 0) Icons.Outlined.MonitorHeart else Icons.Outlined.Checklist, null,
                    tint = tint, modifier = Modifier.size(14.dp))
                Text(if (scale > 1.3f) "${if (running > 0) running else total}" else summary,
                    color = tint, style = XType.base(12 * scale, 1.35f), maxLines = 1)
            }
        }
    }
}

/** Peer drawer entries (app center, new task) share this row. */
@Composable
private fun DrawerEntry(
    icon: ImageVector,
    title: String,
    busy: Boolean = false,
    busyLabel: String = "",
    onClick: () -> Unit,
) {
    val c = LocalXColors.current
    val scale = LocalXFontScale.current
    val content = if (busy) c.secondary else c.text
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp)
            .clip(RoundedCornerShape(UiRadius.md))
            .clickable(enabled = !busy, role = Role.Button, onClick = onClick)
            .semantics { if (busy) stateDescription = busyLabel }
            .padding(horizontal = 10.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(Modifier.size(20.dp), contentAlignment = Alignment.Center) {
            if (busy) {
                CircularProgressIndicator(Modifier.size(16.dp), color = c.secondary, strokeWidth = 2.dp)
            } else {
                Icon(icon, contentDescription = null, tint = content, modifier = Modifier.size(20.dp))
            }
        }
        Text(title, color = content, style = XType.base(15 * scale, 1.3f, FontWeight.Medium),
            maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun DrawerTask(task: TaskCard, onClick: () -> Unit) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val scale = LocalXFontScale.current
    val meta = remember(task.subAgentName, task.status, task.createdAt, en) { drawerTaskMeta(task, en) }
    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(RoundedCornerShape(UiRadius.md))
        .clickable(role = Role.Button, onClick = onClick)
        .padding(horizontal = 14.dp, vertical = 9.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Box(Modifier.size(width = 20.dp, height = (20 * scale).dp), contentAlignment = Alignment.Center) {
            when (drawerTaskMark(task.status)) {
                DrawerTaskMark.Done -> Box(Modifier.size(7.dp).background(c.green, CircleShape))
                DrawerTaskMark.Idle -> Box(Modifier.size(7.dp).background(c.tertiary, CircleShape))
                DrawerTaskMark.Cancelled -> Icon(Icons.Outlined.Close, null, tint = c.tertiary, modifier = Modifier.size(16.dp))
                DrawerTaskMark.Running -> CircularProgressIndicator(
                    Modifier.size(13.dp), color = c.tertiary, strokeWidth = 1.5.dp,
                    trackColor = c.tertiary.copy(alpha = 0.25f),
                )
            }
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(drawerTaskTitle(task),
                color = c.text, style = XType.base(15 * scale, 1.3f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(meta, color = c.secondary, style = XType.base(12 * scale, 1.35f),
                maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}
