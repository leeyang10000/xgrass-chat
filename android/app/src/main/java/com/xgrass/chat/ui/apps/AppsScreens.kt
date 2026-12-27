package com.xgrass.chat.ui.apps

import android.annotation.SuppressLint
import android.graphics.Bitmap
import android.net.Uri
import android.net.http.SslError
import android.os.Message
import android.view.ViewGroup
import android.webkit.ConsoleMessage
import android.webkit.CookieManager
import android.webkit.GeolocationPermissions
import android.webkit.JsResult
import android.webkit.PermissionRequest
import android.webkit.RenderProcessGoneDetail
import android.webkit.SslErrorHandler
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.webkit.ValueCallback
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.webkit.WebViewFeature
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.AppSummary
import com.xgrass.chat.data.AppUrlPolicy
import com.xgrass.chat.data.AppViewerState
import com.xgrass.chat.ui.DividerLine
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.TopBar
import com.xgrass.chat.ui.XButton
import com.xgrass.chat.ui.XTextField
import com.xgrass.chat.ui.XType
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.NoticeBanner
import com.xgrass.chat.ui.components.XInlineIconButton
import java.io.ByteArrayInputStream
import java.util.concurrent.atomic.AtomicBoolean

private fun appStatusLabel(status: String, locale: String): String {
    val zh = locale != "en"
    return when (status) {
        "running" -> if (zh) "运行中" else "Running"
        "error" -> if (zh) "出错" else "Error"
        "uninstalled" -> if (zh) "已卸载" else "Uninstalled"
        "stopped" -> if (zh) "已停止" else "Stopped"
        else -> status.ifEmpty { if (zh) "未知" else "Unknown" }
    }
}

private fun appCategoryLabel(category: String?, locale: String): String {
    val zh = locale != "en"
    val key = category?.trim().orEmpty()
    if (key.isEmpty() || key == "other") return if (zh) "其他" else "Other"
    return when (key) {
        "system" -> if (zh) "系统" else "System"
        "productivity" -> if (zh) "效率" else "Productivity"
        "tools" -> if (zh) "工具" else "Tools"
        "devtools" -> if (zh) "开发" else "Dev tools"
        else -> key
    }
}

@Composable
private fun AppChip(label: String, active: Boolean, onClick: () -> Unit) {
    val c = LocalXColors.current
    Box(
        Modifier
            .heightIn(min = 48.dp)
            .background(if (active) c.blueSoft else c.surface, RoundedCornerShape(UiRadius.sm))
            .border(if (active) 1.dp else UiRadius.hairline, if (active) c.blue else c.border, RoundedCornerShape(UiRadius.sm))
            .clickable { onClick() }
            .padding(horizontal = 14.dp, vertical = 8.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            color = if (active) c.blue else c.text,
            style = XType.base(13f, 1.4f, if (active) FontWeight.SemiBold else FontWeight.Normal),
        )
    }
}

@Composable
private fun LaunchpadActionButton(
    label: String,
    onClick: () -> Unit,
    enabled: Boolean,
    primary: Boolean = false,
) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(UiRadius.sm)
    val bg = when {
        !enabled -> c.surfaceStrong
        primary -> c.blue
        else -> Color.Transparent
    }
    val fg = when {
        !enabled -> c.caption
        primary -> if (c.dark) c.bg else Color.White
        else -> c.text
    }
    Box(
        Modifier
            .heightIn(min = 48.dp)
            .background(bg, shape)
            .then(if (!primary) Modifier.border(UiRadius.hairline, c.borderStrong, shape) else Modifier)
            .clickable(enabled = enabled, onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 10.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, color = fg, style = XType.base(14f, 1.4f, FontWeight.SemiBold))
    }
}

@Composable
fun AppsLaunchpadScreen(
    container: AppContainer,
    onClose: () -> Unit,
    onOpenApp: (String) -> Unit,
) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    fun L(zh: String, en: String) = if (locale == "en") en else zh
    val controller = container.appsController
    val list by controller.listState.collectAsState()
    val session by container.nodeManager.info.collectAsState()
    var query by remember { mutableStateOf("") }
    var category by remember { mutableStateOf("") }
    var diagnosticsOpen by remember { mutableStateOf(false) }

    BackHandler { onClose() }
    LaunchedEffect(session?.generation) {
        if (session != null) controller.refreshList()
    }

    val categories = remember(list.apps) {
        list.apps.mapNotNull { it.category?.trim()?.takeIf { value -> value.isNotEmpty() } }.distinct().sorted()
    }
    val filtered = remember(list.apps, query, category) {
        val needle = query.trim().lowercase()
        list.apps.filter { app ->
            if (category.isNotEmpty() && app.category?.trim() != category) return@filter false
            if (needle.isEmpty()) return@filter true
            val haystack = buildList {
                add(app.name)
                add(app.id)
                add(app.description)
                add(app.category.orEmpty())
                add(app.key)
                app.i18n.values.forEach { entry ->
                    entry.name?.let { add(it) }
                    entry.description?.let { add(it) }
                }
            }.joinToString("\n").lowercase()
            haystack.contains(needle)
        }
    }
    val busy = list.busyKey != null
    val hasActiveFilter = query.trim().isNotEmpty() || category.isNotEmpty()

    Column(Modifier.fillMaxSize().background(c.bg).imePadding().navigationBarsPadding()) {
        TopBar(
            title = L("应用中心", "Apps"),
            subtitle = session?.label,
            onBack = onClose,
            actions = {
                    XInlineIconButton(
                    icon = Icons.Outlined.Refresh,
                    contentDescription = L("刷新应用", "Refresh apps"),
                    onClick = { if (session != null) controller.refreshList() },
                    enabled = session != null && !list.loading,
                    visualSize = 40.dp,
                    iconSize = 20.dp,
                    tint = c.secondary,
                )
            },
        )
        DividerLine()
        Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp)) {
            XTextField(
                value = query,
                onValueChange = { query = it },
                placeholder = L("搜索应用…", "Search apps…"),
                modifier = Modifier.fillMaxWidth(),
                imeAction = ImeAction.Search,
            )
            Spacer(Modifier.height(8.dp))
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                AppChip(L("全部", "All"), active = category.isEmpty()) { category = "" }
                for (entry in categories) {
                    AppChip(appCategoryLabel(entry, locale), active = category == entry) { category = entry }
                }
            }
        }
        DividerLine()
        LazyColumn(
            modifier = Modifier.weight(1f).fillMaxWidth(),
            contentPadding = androidx.compose.foundation.layout.PaddingValues(14.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            if (list.notice != null) {
                item {
                    Column {
                        NoticeBanner(list.notice)
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                            Text(
                                L("知道了", "Dismiss"),
                                color = c.blue,
                                fontSize = 12.sp,
                                modifier = Modifier.clickable { controller.dismissNotice() }.padding(10.dp),
                            )
                        }
                    }
                }
            }
            if (list.error != null) {
                item {
                    Column {
                        ErrorBanner(list.error)
                        Spacer(Modifier.height(6.dp))
                        XButton(L("重试", "Retry"), onClick = { controller.refreshList() }, primary = false, enabled = !list.loading)
                    }
                }
            }
            if (list.actionError != null) {
                item {
                    Column {
                        ErrorBanner(list.actionError)
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                            Text(
                                L("关闭", "Dismiss"),
                                color = c.blue,
                                fontSize = 12.sp,
                                modifier = Modifier.clickable { controller.clearActionError() }.padding(10.dp),
                            )
                        }
                    }
                }
            }
            if (list.diagnostics.isNotEmpty()) {
                item {
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .background(c.surface, RoundedCornerShape(UiRadius.md))
                            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
                            .clickable { diagnosticsOpen = !diagnosticsOpen }
                            .padding(12.dp),
                    ) {
                        Text(
                            L("扫描问题：${list.diagnostics.size}", "Scan issues: ${list.diagnostics.size}"),
                            color = c.warn,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.Medium,
                        )
                        if (diagnosticsOpen) {
                            Spacer(Modifier.height(6.dp))
                            for (item in list.diagnostics) {
                                Text(item.path, color = c.muted, fontSize = 11.sp)
                                Text(item.message, color = c.text, fontSize = 12.sp)
                                Spacer(Modifier.height(4.dp))
                            }
                        }
                    }
                }
            }
            if (list.loading && list.apps.isEmpty()) {
                item {
                    Box(Modifier.fillMaxWidth().padding(vertical = 36.dp), contentAlignment = Alignment.Center) {
                        Text(L("正在加载应用…", "Loading apps…"), color = c.muted, style = MaterialTheme.typography.bodyMedium)
                    }
                }
            }
            if (!list.loading && list.loaded && list.apps.isEmpty() && list.error == null) {
                item {
                    Column(Modifier.fillMaxWidth().padding(vertical = 36.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                        Text(L("还没有安装应用", "No apps installed yet"), style = MaterialTheme.typography.titleMedium)
                        Spacer(Modifier.height(6.dp))
                        Text(
                            L("请先在节点上通过 worker 的 app 工具创建应用。", "Create apps on the node through worker app tools first."),
                            color = c.muted,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
            }
            if (!list.loading && list.apps.isNotEmpty() && filtered.isEmpty() && hasActiveFilter) {
                item {
                    Box(Modifier.fillMaxWidth().padding(vertical = 30.dp), contentAlignment = Alignment.Center) {
                        Text(L("没有匹配的应用", "No matching apps"), color = c.muted, style = MaterialTheme.typography.bodyMedium)
                    }
                }
            }
            items(filtered, key = { it.key }) { app ->
                AppCard(
                    app = app,
                    locale = locale,
                    busy = busy,
                    busyThis = list.busyKey == app.key,
                    enabled = session != null && !busy,
                    onOpen = { onOpenApp(app.key) },
                    onToggle = { controller.toggleApp(app.key) },
                )
            }
            item { Spacer(Modifier.height(16.dp)) }
        }
    }
}

@Composable
private fun AppCard(
    app: AppSummary,
    locale: String,
    busy: Boolean,
    busyThis: Boolean,
    enabled: Boolean,
    onOpen: () -> Unit,
    onToggle: () -> Unit,
) {
    val c = LocalXColors.current
    val zh = locale != "en"
    val name = app.localizedName(locale)
    val description = app.localizedDescription(locale).ifBlank { if (zh) "暂无描述" else "No description" }
    val running = app.isRunning
    val statusColor = when (app.status) {
        "running" -> c.green
        "error" -> c.red
        else -> c.tertiary
    }
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, RoundedCornerShape(UiRadius.md))
            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
            .padding(14.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            AppIcon(
                icon = app.icon,
                size = 42.dp,
                modifier = Modifier.padding(end = 10.dp),
                appKey = app.key,
                logo = app.logo,
            )
            Column(Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                    if (app.isDev) {
                        Spacer(Modifier.width(6.dp))
                        Box(Modifier.background(c.blueSoft, RoundedCornerShape(6.dp)).padding(horizontal = 6.dp, vertical = 2.dp)) {
                            Text("DEV", color = c.blue, fontSize = 10.sp, fontWeight = FontWeight.SemiBold)
                        }
                    }
                    if (app.builtin) {
                        Spacer(Modifier.width(6.dp))
                        Box(Modifier.background(c.bubble, RoundedCornerShape(6.dp)).padding(horizontal = 6.dp, vertical = 2.dp)) {
                            Text(if (zh) "内置" else "Built-in", color = c.muted, fontSize = 10.sp)
                        }
                    }
                }
                Spacer(Modifier.height(4.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.size(7.dp).background(statusColor, RoundedCornerShape(4.dp)))
                    Spacer(Modifier.width(5.dp))
                    Text(appStatusLabel(app.status, locale), color = statusColor, fontSize = 12.sp)
                    if (!app.category.isNullOrBlank()) {
                        Spacer(Modifier.width(8.dp))
                        Text(appCategoryLabel(app.category, locale), color = c.muted, fontSize = 12.sp)
                    }
                    if (app.version.isNotBlank()) {
                        Spacer(Modifier.width(8.dp))
                        Text("v${app.version}", color = c.muted, fontSize = 12.sp)
                    }
                }
            }
        }
        Spacer(Modifier.height(8.dp))
        Text(description, color = c.muted, style = MaterialTheme.typography.bodySmall)
        if (!app.error.isNullOrBlank()) {
            Spacer(Modifier.height(6.dp))
            Text(app.error, color = c.danger, style = MaterialTheme.typography.bodySmall)
        }
        if (app.diagnostics.isNotEmpty()) {
            Spacer(Modifier.height(6.dp))
            Text(app.diagnostics.joinToString("\n"), color = c.warn, fontSize = 11.sp)
        }
        Spacer(Modifier.height(10.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            LaunchpadActionButton(
                label = if (busyThis) (if (zh) "处理中…" else "Working…") else (if (zh) "打开" else "Open"),
                onClick = onOpen,
                enabled = enabled,
                primary = true,
            )
            LaunchpadActionButton(
                label = when {
                    busyThis -> if (zh) "处理中…" else "Working…"
                    running -> if (zh) "停止" else "Stop"
                    else -> if (zh) "启动" else "Start"
                },
                onClick = onToggle,
                enabled = enabled,
            )
            if (running) {
                Text(
                    if (zh) "停止会影响节点上的应用运行时" else "Stopping affects the node runtime",
                    color = c.muted,
                    fontSize = 11.sp,
                    modifier = Modifier.weight(1f),
                )
            }
        }
    }
}

@Composable
fun AppViewerScreen(
    container: AppContainer,
    state: AppViewerState,
    tasksActive: Boolean,
    onOpenTask: (Int) -> Unit,
    onOpenLibrary: (Int) -> Unit = {},
    onOpenKnowledge: (String) -> Unit = {},
    onBack: () -> Unit,
) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    fun L(zh: String, en: String) = if (locale == "en") en else zh
    if (state is AppViewerState.Closed) return
    val controller = container.appsController
    BackHandler { onBack() }
    when (state) {
        is AppViewerState.Opening -> {
            Column(Modifier.fillMaxSize().background(c.bg)) {
                TopBar(title = state.appName ?: L("应用", "App"), onBack = onBack)
                DividerLine()
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Text(L("正在打开应用…", "Opening app…"), color = c.muted, style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
        is AppViewerState.Closing -> {
            Column(Modifier.fillMaxSize().background(c.bg)) {
                TopBar(title = state.appName ?: L("应用", "App"), onBack = null)
                DividerLine()
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Text(L("正在关闭应用…", "Closing app…"), color = c.muted, style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
        is AppViewerState.Failed -> {
            Column(Modifier.fillMaxSize().background(c.bg)) {
                TopBar(title = state.appName ?: L("应用", "App"), onBack = onBack)
                DividerLine()
                Column(
                    Modifier.fillMaxSize().padding(24.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.Center,
                ) {
                    ErrorBanner(state.message)
                    Spacer(Modifier.height(14.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        if (state.retryable && state.appKey != null) {
                            XButton(L("重新打开", "Reopen"), onClick = { controller.retryFailed() }, primary = true)
                        }
                        XButton(L("返回", "Back"), onClick = onBack, primary = false)
                    }
                }
            }
        }
        is AppViewerState.Showing -> {
            Column(Modifier.fillMaxSize().background(c.bg).imePadding().navigationBarsPadding()) {
                TopBar(
                    title = state.appName,
                    onBack = onBack,
                    actions = {
                            XInlineIconButton(
                            icon = Icons.Outlined.Refresh,
                            contentDescription = L("刷新应用", "Refresh app"),
                            onClick = { controller.refreshActiveApp() },
                            visualSize = 40.dp,
                            iconSize = 20.dp,
                            tint = c.secondary,
                        )
                    },
                )
                DividerLine()
                if (state.builtin && state.appKey == "release:tasks" && !WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) {
                    NoticeBanner(
                        L(
                            "当前 System WebView 不支持原生任务详情桥，任务卡片无法打开原生详情。",
                            "This System WebView does not support the native task-detail bridge.",
                        ),
                        Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                    )
                }
                Box(Modifier.weight(1f).fillMaxWidth()) {
                    androidx.compose.runtime.key(state.openId) {
                        AppWebView(
                            container = container,
                            state = state,
                            tasksActive = tasksActive,
                            onOpenTask = onOpenTask,
                            onOpenLibrary = onOpenLibrary,
                            onOpenKnowledge = onOpenKnowledge,
                        )
                    }
                }
            }
        }
        AppViewerState.Closed -> Unit
    }
}

private data class JsDialogState(
    val message: String,
    val isConfirm: Boolean,
    val result: JsResult,
)

@SuppressLint("SetJavaScriptEnabled")
@Composable
private fun AppWebView(
    container: AppContainer,
    state: AppViewerState.Showing,
    tasksActive: Boolean,
    onOpenTask: (Int) -> Unit,
    onOpenLibrary: (Int) -> Unit,
    onOpenKnowledge: (String) -> Unit,
) {
    val c = LocalXColors.current
    val host = container.appsViewHost
    val controller = container.appsController
    val locale = LocalAppLocale.current
    val activeState = rememberUpdatedState(tasksActive)
    val openTaskState = rememberUpdatedState(onOpenTask)
    val openLibraryState = rememberUpdatedState(onOpenLibrary)
    val openKnowledgeState = rememberUpdatedState(onOpenKnowledge)
    val bridge = remember(state.openId) {
        TasksNativeBridge(
            expectedOrigin = state.origin,
            isStillValid = {
                val current = controller.viewerState.value
                current is AppViewerState.Showing &&
                    current.openId == state.openId &&
                    container.nodeManager.isCurrent(state.generation)
            },
            isActive = { activeState.value },
            onOpenTask = { id -> openTaskState.value(id) },
            onOpenLibrary = { id -> openLibraryState.value(id) },
            onOpenKnowledge = { id -> openKnowledgeState.value(id) },
            pendingLibraryTask = {
                if (state.appKey == "release:library") controller.consumePendingLibraryTask() else null
            },
            pendingKnowledgeArtifact = {
                if (state.appKey == "release:knowledge") controller.consumePendingKnowledgeArtifact() else null
            },
            pathPrefix = when (state.appKey) {
                "release:library" -> TasksNativeBridge.LIBRARY_PATH_PREFIX
                "release:knowledge" -> TasksNativeBridge.KNOWLEDGE_PATH_PREFIX
                else -> TasksNativeBridge.TASKS_PATH_PREFIX
            },
        )
    }
    var jsDialog by remember(state.openId) { mutableStateOf<JsDialogState?>(null) }

    DisposableEffect(state.openId) {
        onDispose { bridge.detach() }
    }
    LaunchedEffect(state.openId, tasksActive) {
        bridge.syncActive()
    }

    // Only the trusted built-in Knowledge app may pick local files. The
    // WebView hands us its ValueCallback and we return content:// URIs via the
    // system document picker; every other app keeps the deny behavior.
    var fileChooserCallback by remember(state.openId) {
        mutableStateOf<ValueCallback<Array<Uri>>?>(null)
    }
    val knowledgeFilePicker = rememberLauncherForActivityResult(
        ActivityResultContracts.StartActivityForResult(),
    ) { result ->
        val callback = fileChooserCallback
        fileChooserCallback = null
        if (callback == null) return@rememberLauncherForActivityResult
        val uris = WebChromeClient.FileChooserParams.parseResult(result.resultCode, result.data)
        callback.onReceiveValue(uris)
    }
    val isTrustedKnowledge = state.builtin && state.appKey == "release:knowledge"

    Box(Modifier.fillMaxSize()) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { ctx ->
                val webView = WebView(ctx).apply {
                    layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
                    settings.javaScriptEnabled = true
                    settings.domStorageEnabled = true
                    settings.allowFileAccess = false
                    settings.allowContentAccess = false
                    @Suppress("DEPRECATION")
                    settings.allowFileAccessFromFileURLs = false
                    @Suppress("DEPRECATION")
                    settings.allowUniversalAccessFromFileURLs = false
                    settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
                    settings.javaScriptCanOpenWindowsAutomatically = false
                    settings.setSupportMultipleWindows(false)
                    settings.builtInZoomControls = false
                    settings.displayZoomControls = false
                    settings.setGeolocationEnabled(false)
                    isVerticalScrollBarEnabled = false
                    isHorizontalScrollBarEnabled = false
                }
                val cookieManager = CookieManager.getInstance()
                cookieManager.setAcceptCookie(true)
                cookieManager.setAcceptThirdPartyCookies(webView, false)
                webView.setDownloadListener { _, _, _, _, _ -> /* downloads blocked */ }

                val sslNotified = AtomicBoolean(false)
                webView.webViewClient = object : WebViewClient() {
                    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                        if (!request.isForMainFrame) {
                            return !AppUrlPolicy.isAllowedAbsoluteUrl(
                                request.url.toString(), state.origin, state.entry.pathPrefix,
                            )
                        }
                        return !AppUrlPolicy.isAllowedAbsoluteUrl(
                            request.url.toString(), state.origin, state.entry.pathPrefix,
                        )
                    }

                    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                        val url = request.url.toString()
                        val scheme = request.url.scheme?.lowercase().orEmpty()
                        if (scheme == "data" || scheme == "blob" || scheme == "about") return null
                        if (AppUrlPolicy.isAllowedAbsoluteUrl(url, state.origin, state.entry.pathPrefix)) return null
                        return WebResourceResponse(
                            "text/plain",
                            "utf-8",
                            403,
                            "Forbidden",
                            emptyMap(),
                            ByteArrayInputStream(ByteArray(0)),
                        )
                    }

                    override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                        if (!request.isForMainFrame) return
                        controller.onWebLoadFailed(state.openId, "加载应用页面失败：${error.description}")
                    }

                    override fun onReceivedHttpError(view: WebView, request: WebResourceRequest, errorResponse: WebResourceResponse) {
                        if (!request.isForMainFrame) return
                        val status = errorResponse.statusCode
                        if (status >= 400) {
                            val message = if (status == 401 || status == 403) {
                                if (locale == "en") "App session is invalid or expired. Reopen the app." else "应用会话无效或已过期，请重新打开应用。"
                            } else {
                                "HTTP $status"
                            }
                            controller.onWebLoadFailed(state.openId, message)
                        }
                    }

                    override fun onReceivedSslError(view: WebView, handler: SslErrorHandler, error: SslError) {
                        // Never proceed() on SSL errors, never disable hostname checks.
                        handler.cancel()
                        if (sslNotified.compareAndSet(false, true)) {
                            controller.onWebSslError(state.openId)
                        }
                    }

                    override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                        controller.onRenderProcessGone(state.openId)
                        return true
                    }

                    override fun onPageStarted(view: WebView, url: String?, favicon: Bitmap?) {
                        // Keep the WebView on the validated node/app origin only.
                    }
                }
                webView.webChromeClient = object : WebChromeClient() {
                    override fun onJsAlert(view: WebView, url: String?, message: String?, result: JsResult): Boolean {
                        jsDialog = JsDialogState(message.orEmpty(), false, result)
                        return true
                    }

                    override fun onJsConfirm(view: WebView, url: String?, message: String?, result: JsResult): Boolean {
                        jsDialog = JsDialogState(message.orEmpty(), true, result)
                        return true
                    }

                    override fun onJsPrompt(view: WebView, url: String?, message: String?, defaultValue: String?, result: android.webkit.JsPromptResult): Boolean {
                        result.cancel()
                        return true
                    }

                    override fun onPermissionRequest(request: PermissionRequest) {
                        request.deny()
                    }

                    override fun onShowFileChooser(
                        webView: WebView,
                        filePathCallback: ValueCallback<Array<Uri>>?,
                        fileChooserParams: FileChooserParams,
                    ): Boolean {
                        if (!isTrustedKnowledge) {
                            filePathCallback?.onReceiveValue(null)
                            return false
                        }
                        fileChooserCallback?.onReceiveValue(null)
                        fileChooserCallback = filePathCallback
                        return try {
                            knowledgeFilePicker.launch(fileChooserParams.createIntent())
                            true
                        } catch (_: Throwable) {
                            fileChooserCallback = null
                            filePathCallback?.onReceiveValue(null)
                            false
                        }
                    }

                    override fun onCreateWindow(view: WebView, isDialog: Boolean, isUserGesture: Boolean, resultMsg: Message): Boolean = false

                    override fun onGeolocationPermissionsShowPrompt(origin: String, callback: GeolocationPermissions.Callback) {
                        callback.invoke(origin, false, false)
                    }

                    override fun onConsoleMessage(consoleMessage: ConsoleMessage): Boolean = true
                }

                if (state.builtin && (state.appKey == "release:tasks" || state.appKey == "release:library" || state.appKey == "release:knowledge")) {
                    bridge.attach(webView)
                }
                host.attach(webView)
                webView.loadUrl(state.origin.trimEnd('/') + state.entry.relativeUrl)
                webView
            },
            update = { _ -> },
            onRelease = { view ->
                bridge.detach()
                host.detach(view)
            },
        )

        jsDialog?.let { dialog ->
            AlertDialog(
                onDismissRequest = {
                    jsDialog = null
                    dialog.result.cancel()
                },
                title = { Text(state.appName) },
                text = { Text(dialog.message) },
                confirmButton = {
                    Text(
                        if (locale == "en") "OK" else "确定",
                        color = c.blue,
                        fontWeight = FontWeight.Medium,
                        modifier = Modifier.clickable {
                            jsDialog = null
                            dialog.result.confirm()
                        }.padding(12.dp),
                    )
                },
                dismissButton = if (dialog.isConfirm) {
                    {
                        Text(
                            if (locale == "en") "Cancel" else "取消",
                            color = c.muted,
                            modifier = Modifier.clickable {
                                jsDialog = null
                                dialog.result.cancel()
                            }.padding(12.dp),
                        )
                    }
                } else null,
            )
        }
    }
}
