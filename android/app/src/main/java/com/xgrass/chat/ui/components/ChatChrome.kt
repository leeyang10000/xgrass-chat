package com.xgrass.chat.ui.components

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Apps
import androidx.compose.material.icons.outlined.BarChart
import androidx.compose.material.icons.outlined.Block
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.MoreHoriz
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material.icons.outlined.Sync
import androidx.compose.material.icons.outlined.VerticalSplit
import androidx.compose.material.icons.outlined.Wifi
import androidx.compose.material.icons.outlined.WifiOff
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.domain.ChatState
import com.xgrass.chat.ui.BrandMark
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.LocalXFontScale
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.XType

enum class StatusTone { Ok, Progress, Warn, Danger, Idle }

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
fun ChatTopBar(session: SessionInfo?, chat: ChatState, onOpenDrawer: () -> Unit) {
    val c = LocalXColors.current
    val scale = LocalXFontScale.current
    val en = LocalAppLocale.current == "en"
    val title = session?.label?.takeIf { it.isNotBlank() } ?: "Xgrass"
    val (icon, color, status) = when (chat.streamStatus) {
        "open" -> Triple(Icons.Outlined.Link, c.green, if (en) "Connected" else "已连接")
        "connecting" -> Triple(Icons.Outlined.MoreHoriz, c.amber, if (en) "Connecting" else "连接中")
        "reconnecting" -> Triple(Icons.Outlined.Sync, c.amber, if (en) "Reconnecting" else "重连中")
        "unauthorized" -> Triple(Icons.Outlined.Lock, c.red, if (en) "Auth expired" else "鉴权失效")
        "forbidden" -> Triple(Icons.Outlined.Block, c.red, if (en) "Access denied" else "权限不足")
        else -> Triple(Icons.Outlined.WifiOff, c.secondary, if (en) "Disconnected" else "已断开")
    }
    val stats = chat.stats
    var showUsage by rememberSaveable(session?.generation) { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth().statusBarsPadding()) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = UiMetrics.headerHeight.dp).padding(horizontal = 12.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.width(64.dp)) {
                XInlineIconButton(Icons.Outlined.VerticalSplit, if (en) "Menu" else "菜单", onOpenDrawer,
                    visualSize = 44.dp, iconSize = 20.dp, tint = c.text, touchSize = 48.dp)
            }
            Row(
                Modifier.weight(1f).clearAndSetSemantics { heading(); contentDescription = "$title, $status" },
                horizontalArrangement = Arrangement.Center,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(icon, null, tint = color, modifier = Modifier.size(21.dp))
                Spacer(Modifier.width(6.dp))
                Text(title, color = c.text, style = XType.base(minOf(17 * scale, 28f), 1.3f, FontWeight.Medium),
                    maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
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
        Box(Modifier.fillMaxWidth().height(UiRadius.hairline).background(c.border))
    }
    if (showUsage && stats.hasData) UsageSheet(stats.metrics, stats) { showUsage = false }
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
    content: @Composable () -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val focusManager = LocalFocusManager.current
    val taskScope = rememberCoroutineScope()
    val progress = remember { Animatable(if (open) 1f else 0f) }
    val drawerSpring = spring<Float>(dampingRatio = 0.9f, stiffness = 340f)
    var draggingDrawer by remember { mutableStateOf(false) }
    LaunchedEffect(open) {
        if (draggingDrawer) return@LaunchedEffect
        progress.animateTo(if (open) 1f else 0f, drawerSpring)
    }
    var taskQuery by rememberSaveable { mutableStateOf("") }
    var taskItems by remember { mutableStateOf<List<TaskCard>>(emptyList()) }
    var taskHasMore by remember { mutableStateOf(false) }
    var taskBeforeId by remember { mutableStateOf<Int?>(null) }
    var taskTotal by remember { mutableStateOf(0) }
    var taskLoading by remember { mutableStateOf(false) }
    val taskListState = rememberLazyListState()
    fun loadOlderTasks() {
        val before = taskBeforeId
        if (taskLoading || !taskHasMore || before == null) return
        taskLoading = true
        taskScope.launch {
            try {
                val page = runCatching { container.taskRepository.listTasks(before) }.getOrNull()
                if (page != null) {
                    val known = taskItems.map { it.taskId }.toSet()
                    taskItems = taskItems + page.tasks.filter { it.taskId !in known }
                    taskHasMore = page.hasMore
                    taskBeforeId = page.beforeId
                    taskTotal = page.total
                }
            } finally {
                taskLoading = false
            }
        }
    }
    LaunchedEffect(session?.generation) {
        if (session == null) return@LaunchedEffect
        taskLoading = true
        val page = runCatching { container.taskRepository.listTasks(null) }.getOrNull()
        if (page != null) {
            taskItems = page.tasks
            taskHasMore = page.hasMore
            taskBeforeId = page.beforeId
            taskTotal = page.total
        }
        taskLoading = false
    }
    BackHandler(enabled = open, onBack = onDismiss)
    BoxWithConstraints(modifier.fillMaxSize().background(c.bg).clipToBounds()) {
        val safe = WindowInsets.safeDrawing.asPaddingValues()
        val left = safe.calculateLeftPadding(LocalLayoutDirection.current)
        val width = UiMetrics.drawerWidth(maxWidth.value, left.value).dp
        val widthPx = with(LocalDensity.current) { width.toPx() }
        val drawerDrag = rememberDraggableState { delta ->
            if (widthPx <= 0f) return@rememberDraggableState
            taskScope.launch {
                progress.snapTo((progress.value + delta / widthPx).coerceIn(0f, 1f))
            }
        }
        fun settleFromDrag(velocity: Float) {
            val shouldOpen = UiMetrics.drawerShouldOpen(progress.value, velocity)
            draggingDrawer = false
            if (shouldOpen != open) {
                if (shouldOpen) onOpen() else onDismiss()
            } else {
                taskScope.launch { progress.animateTo(if (shouldOpen) 1f else 0f, drawerSpring) }
            }
        }
        val focus = remember { FocusRequester() }
        LaunchedEffect(open) {
            if (open) {
                focusManager.clearFocus(force = true)
                focus.requestFocus()
            }
        }
        Column(
                Modifier.width(width).fillMaxHeight().graphicsLayer { translationX = (progress.value - 1f) * size.width }
                    .padding(start = left).statusBarsPadding().navigationBarsPadding()
                    .focusRequester(focus).focusable().semantics { paneTitle = if (en) "Navigation drawer" else "导航抽屉" },
            ) {
                val scale = LocalXFontScale.current
                Text("Xgrass", color = c.text, style = XType.base(26 * scale, 1.25f, FontWeight.SemiBold),
                    modifier = Modifier.padding(start = 20.dp, top = 6.dp, bottom = 18.dp))
                val baseTasks = remember(taskItems, chat.entries) { if (taskItems.isNotEmpty()) taskItems else chat.recentTasks }
                val needle = taskQuery.trim().lowercase()
                val tasks = remember(baseTasks, needle) {
                    if (needle.isEmpty()) baseTasks else baseTasks.filter { task ->
                        listOf(
                            task.title, task.task, task.subAgentName, task.className,
                            "#${task.taskId}", task.status, taskStatusLabel(task.status),
                        ).joinToString("\n").lowercase().contains(needle)
                    }
                }
                val running = baseTasks.count { it.status == "pending" || it.status == "running" || it.status == "waiting_user" || it.status == "sleeping" }
                val countLabel = if (en) "$running running · ${maxOf(taskTotal, baseTasks.size)} total"
                else "运行中 $running · 共 ${maxOf(taskTotal, baseTasks.size)}"
                Column(Modifier.padding(horizontal = 10.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    DrawerEntry(null, if (en) "Chat" else "当前对话", onDismiss)
                    DrawerEntry(Icons.Outlined.Wifi, if (en) "Connection" else "连接与设备", onOpenConnection)
                    DrawerEntry(Icons.Outlined.Apps, if (en) "Apps" else "应用中心", onOpenApps)
                }
                Row(
                    Modifier.padding(start = 22.dp, end = 22.dp, top = 20.dp, bottom = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(if (en) "Tasks" else "任务", color = c.secondary,
                        style = XType.base(13 * scale, 1.3f, FontWeight.Medium),
                        modifier = Modifier.semantics { heading() })
                    Spacer(Modifier.weight(1f))
                    Text(countLabel, color = c.tertiary, style = XType.caption(scale))
                }
                Box(Modifier.padding(horizontal = 10.dp, vertical = 4.dp)) {
                    DrawerTaskSearch(taskQuery, en) { taskQuery = it }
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
                    LazyColumn(
                        state = taskListState,
                        modifier = Modifier.fillMaxSize().padding(horizontal = 10.dp),
                    ) {
                        items(tasks, key = { it.taskId }) { task -> DrawerTask(task) { onOpenTask(task.taskId) } }
                        item {
                            Box(
                                Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(horizontal = 12.dp),
                                contentAlignment = if (taskLoading || tasks.isEmpty()) Alignment.Center else Alignment.CenterStart,
                            ) {
                                when {
                                    taskLoading -> CircularProgressIndicator(
                                        Modifier.size(20.dp).semantics {
                                            contentDescription = if (en) "Loading more tasks" else "正在加载任务"
                                        },
                                        color = c.secondary,
                                        strokeWidth = 2.dp,
                                    )
                                    tasks.isEmpty() -> Text(
                                        if (needle.isNotEmpty()) (if (en) "No matching tasks" else "没有匹配的任务")
                                        else (if (en) "No tasks yet" else "暂无任务"),
                                        color = c.secondary, style = XType.body(scale),
                                    )
                                }
                            }
                            Spacer(Modifier.height(32.dp))
                        }
                    }
                    Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(32.dp)
                        .background(Brush.verticalGradient(listOf(Color.Transparent, c.bg))))
                }
                val account by container.connections.account.collectAsState()
                val email = account.user?.email?.takeIf { it.isNotBlank() }
                Row(Modifier.fillMaxWidth().padding(start = 10.dp, end = 10.dp, top = 6.dp, bottom = 8.dp),
                    verticalAlignment = Alignment.CenterVertically) {
                    Row(Modifier.weight(1f).heightIn(min = 48.dp).clickable(role = Role.Button, onClick = onOpenConnection)
                        .padding(start = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.size(32.dp).background(c.blueSoft, CircleShape), contentAlignment = Alignment.Center) {
                            if (email == null) BrandMark(22.dp)
                            else Text(email.take(1).uppercase(), color = c.blue, style = XType.base(13f, 1.3f, FontWeight.SemiBold))
                        }
                        Spacer(Modifier.width(8.dp))
                        Text(email ?: session?.label.orEmpty(), color = c.text, style = XType.base(13 * scale, 1.3f, FontWeight.Medium),
                            maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    XInlineIconButton(Icons.Outlined.Apps, if (en) "Apps" else "应用中心", onOpenApps, tint = c.text, iconSize = 20.dp)
                    XInlineIconButton(Icons.Outlined.Settings, if (en) "Settings" else "设置", onOpenSettings, tint = c.text, iconSize = 20.dp)
                }
            }
        // Transform the existing layer only: changing its constraints would reflow the transcript.
        Box(Modifier.fillMaxSize().graphicsLayer {
            val t = progress.value
            transformOrigin = TransformOrigin(0f, 0.5f)
            scaleX = 1f - (1f - UiMetrics.drawerCardScale) * t
            scaleY = scaleX
            translationX = width.toPx() * t
            shadowElevation = 24.dp.toPx() * t
            shape = RoundedCornerShape((UiMetrics.drawerCardRadius * t).dp)
            clip = t > 0f
        }.background(c.bg).then(if (open) Modifier.clearAndSetSemantics {} else Modifier)) { content() }
        if (open) {
            Box(
                Modifier.fillMaxSize().padding(start = width)
                    .clickable(remember { MutableInteractionSource() }, null, role = Role.Button, onClick = onDismiss)
                    .semantics { contentDescription = if (en) "Close menu" else "关闭菜单" }
                    .draggable(
                        state = drawerDrag,
                        orientation = Orientation.Horizontal,
                        onDragStarted = { draggingDrawer = true },
                        onDragStopped = { velocity -> settleFromDrag(velocity) },
                    ),
            )
        } else {
            Box(
                Modifier.padding(top = safe.calculateTopPadding() + UiMetrics.headerHeight.dp)
                    .width(28.dp).fillMaxHeight()
                    .draggable(
                        state = drawerDrag,
                        orientation = Orientation.Horizontal,
                        onDragStarted = { draggingDrawer = true },
                        onDragStopped = { velocity -> settleFromDrag(velocity) },
                    ),
            )
        }
    }
}

@Composable
private fun DrawerTaskSearch(query: String, en: Boolean, onChange: (String) -> Unit) {
    val c = LocalXColors.current
    val scale = LocalXFontScale.current
    val shape = RoundedCornerShape(UiRadius.md)
    val fieldStyle = XType.caption(scale)
    Row(
        Modifier.fillMaxWidth().height(44.dp)
            .border(1.dp, c.borderStrong, shape)
            .background(c.surface, shape)
            .padding(horizontal = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(Icons.Outlined.Search, contentDescription = null, tint = c.tertiary, modifier = Modifier.size(16.dp))
        Box(Modifier.weight(1f).fillMaxHeight(), contentAlignment = Alignment.CenterStart) {
            if (query.isEmpty()) {
                Text(if (en) "Search tasks" else "搜索任务", color = c.tertiary, style = fieldStyle)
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

@Composable
private fun DrawerEntry(icon: ImageVector?, title: String, onClick: () -> Unit) {
    val c = LocalXColors.current
    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(RoundedCornerShape(16.dp))
        .background(if (icon == null) c.bgSoft else Color.Transparent).clickable(role = Role.Button, onClick = onClick)
        .semantics { selected = icon == null }.padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(28.dp), contentAlignment = Alignment.Center) {
            if (icon == null) BrandMark(26.dp) else Icon(icon, null, tint = c.text, modifier = Modifier.size(20.dp))
        }
        Spacer(Modifier.width(12.dp))
        Text(title, color = c.text, style = XType.base(16 * LocalXFontScale.current, 1.3f,
            if (icon == null) FontWeight.Medium else FontWeight.Normal), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun DrawerTask(task: TaskCard, onClick: () -> Unit) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val scale = LocalXFontScale.current
    val tone = when (task.status) {
        "completed" -> StatusTone.Ok
        "failed" -> StatusTone.Danger
        "pending", "running" -> StatusTone.Progress
        "waiting_user" -> StatusTone.Warn
        else -> StatusTone.Idle
    }
    val status = if (!en) taskStatusLabel(task.status) else when (task.status) {
        "waiting_user" -> "Waiting"
        else -> task.status.replaceFirstChar { it.uppercase() }
    }
    Column(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(role = Role.Button, onClick = onClick)
        .padding(horizontal = 12.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(task.task.ifEmpty { if (en) "Task #${task.taskId}" else "任务 #${task.taskId}" },
            color = c.text, style = XType.base(15 * scale, 1.3f), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            StatusDot(tone)
            val agent = task.subAgentName.takeIf { it.isNotBlank() }?.let { " · $it" }.orEmpty()
            Text("$status  #${task.taskId}$agent", color = c.secondary, style = XType.caption(scale),
                maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}
