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
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowLeft
import androidx.compose.material.icons.outlined.Cancel
import androidx.compose.material.icons.outlined.DeleteOutline
import androidx.compose.material.icons.outlined.FileDownload
import androidx.compose.material.icons.outlined.FileUpload
import androidx.compose.material.icons.outlined.GridView
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.MoreHoriz
import androidx.compose.material.icons.outlined.PlayCircle
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.StopCircle
import androidx.compose.material.icons.outlined.WarningAmber
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.webkit.WebViewFeature
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.AppExportZip
import com.xgrass.chat.data.AppSummary
import com.xgrass.chat.data.AppUrlPolicy
import com.xgrass.chat.data.AppViewerState
import com.xgrass.chat.domain.AppWebTls
import androidx.compose.material3.MaterialTheme
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.TopBar
import com.xgrass.chat.ui.XButton
import com.xgrass.chat.ui.components.NoticeTone
import com.xgrass.chat.ui.components.XNoticeBanner
import com.xgrass.chat.ui.XType
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.NoticeBanner
import com.xgrass.chat.ui.components.XDialogActionButton
import com.xgrass.chat.ui.components.XDialogShell
import com.xgrass.chat.ui.components.XInlineIconButton
import com.xgrass.chat.ui.components.showAppToast
import java.io.ByteArrayInputStream
import java.util.concurrent.atomic.AtomicBoolean

@Composable
private fun appText(size: Float, lineHeight: Float, weight: FontWeight = FontWeight.Normal) =
    XType.base(size * MaterialTheme.typography.bodyMedium.fontSize.value / 14f, lineHeight, weight)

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
        Modifier.clip(CircleShape).selectable(active, role = Role.RadioButton, onClick = onClick)
            .heightIn(min = 48.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            color = if (active) c.blue else c.secondary,
            style = appText(12f, 1.4f, if (active) FontWeight.SemiBold else FontWeight.Normal),
            modifier = Modifier.background(if (active) c.blueSoft else c.bgSoft, CircleShape)
                .border(UiRadius.hairline, if (active) c.blueBorder else c.border, CircleShape)
                .padding(horizontal = 12.dp, vertical = 7.dp),
        )
    }
}

@Composable
private fun AppSearch(query: String, onChange: (String) -> Unit) {
    val c = LocalXColors.current
    val zh = LocalAppLocale.current != "en"
    val focus = LocalFocusManager.current
    var focused by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(UiRadius.md)
    BasicTextField(
        value = query,
        onValueChange = onChange,
        modifier = Modifier.fillMaxWidth().onFocusChanged { focused = it.isFocused },
        singleLine = true,
        textStyle = MaterialTheme.typography.bodyMedium.copy(color = c.text),
        cursorBrush = SolidColor(c.blue),
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { focus.clearFocus() }),
    ) { field ->
        Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp).background(c.bgSoft, shape)
                .border(UiRadius.hairline, if (focused) c.blue else c.border, shape).padding(start = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Icon(Icons.Outlined.Search, null, Modifier.size(20.dp), tint = c.tertiary)
            Box(Modifier.weight(1f)) {
                if (query.isEmpty()) Text(if (zh) "搜索应用" else "Search apps", style = MaterialTheme.typography.bodyMedium, color = c.tertiary)
                field()
            }
            if (query.isNotEmpty()) {
                XInlineIconButton(Icons.Outlined.Cancel, if (zh) "清空搜索" else "Clear search", { onChange("") })
            }
        }
    }
}

@Composable
private fun AppProgress(label: String) {
    val c = LocalXColors.current
    Row(
        Modifier.fillMaxWidth().padding(vertical = 36.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterHorizontally),
    ) {
        CircularProgressIndicator(Modifier.size(18.dp), color = c.blue, strokeWidth = 2.dp)
        Text(label, color = c.tertiary, style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
private fun AppEmptyState(title: String, subtitle: String, failed: Boolean = false) {
    val c = LocalXColors.current
    Column(
        Modifier.fillMaxWidth().padding(vertical = 30.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(if (failed) Icons.Outlined.WarningAmber else Icons.Outlined.GridView, null,
            Modifier.size(40.dp), tint = if (failed) c.amber else c.tertiary)
        Text(title, color = c.text, style = MaterialTheme.typography.titleMedium)
        Text(subtitle, color = c.secondary, style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center)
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
    var query by rememberSaveable(session?.generation) { mutableStateOf("") }
    var category by rememberSaveable(session?.generation) { mutableStateOf("") }
    var detailKey by rememberSaveable(session?.generation) { mutableStateOf<String?>(null) }
    var diagnosticsOpen by rememberSaveable(session?.generation) { mutableStateOf(true) }
    val context = LocalContext.current
    var pendingExport by remember { mutableStateOf<AppExportZip?>(null) }
    val createZip = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
        val export = pendingExport
        pendingExport = null
        if (uri != null && export != null) {
            val ok = runCatching {
                context.contentResolver.openOutputStream(uri)?.use { it.write(export.bytes) }
                    ?: error("no output stream")
            }.isSuccess
            showAppToast(context, if (ok) L("已导出 ${export.fileName}", "Exported ${export.fileName}")
            else L("导出文件写入失败", "Failed to save exported file"))
        }
    }
    val openZip = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            val bytes = runCatching {
                context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
            }.getOrNull()
            if (bytes == null) {
                showAppToast(context, L("读取压缩包失败", "Failed to read zip"))
            } else {
                val name = uri.lastPathSegment?.substringAfterLast('/').orEmpty().ifBlank { "app.zip" }
                controller.installZip(bytes, name)
            }
        }
    }
    LaunchedEffect(pendingExport) {
        pendingExport?.let { export -> createZip.launch(export.fileName) }
    }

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
    val detail = list.apps.firstOrNull { it.key == detailKey }
    LaunchedEffect(list.loaded, list.apps) {
        if (list.loaded) {
            if (category !in categories) category = ""
            if (detail == null) detailKey = null
        }
    }
    if (detail != null) {
        AppDetailSheet(
            app = detail,
            enabled = session != null && !busy,
            busy = list.busyKey == detail.key,
            actionError = list.actionError,
            onDismiss = { detailKey = null },
            onOpen = { detailKey = null; onOpenApp(detail.key) },
            onToggle = { controller.toggleApp(detail.key) },
            onExport = { controller.exportZip(detail.key) { result -> result.getOrNull()?.let { pendingExport = it } } },
            onUninstall = { purge -> detailKey = null; controller.uninstallApp(detail.key, purge) },
        )
    }
    Column(Modifier.fillMaxSize().background(c.bg).imePadding().navigationBarsPadding()) {
        TopBar(
            title = L("应用中心", "Apps"),
            subtitle = L("${list.apps.size} 个应用", if (list.apps.size == 1) "1 app" else "${list.apps.size} apps"),
            onBack = onClose,
            actions = {
                XInlineIconButton(
                    icon = Icons.Outlined.FileUpload,
                    contentDescription = L("导入应用压缩包", "Import app zip"),
                    onClick = { openZip.launch(arrayOf("application/zip", "application/octet-stream", "*/*")) },
                    enabled = session != null && !busy,
                    tint = c.secondary,
                )
                XInlineIconButton(
                    icon = Icons.Outlined.Refresh,
                    contentDescription = L("刷新列表", "Refresh apps"),
                    onClick = controller::refreshList,
                    enabled = session != null && !list.loading,
                    tint = c.secondary,
                )
            },
        )
        LazyVerticalGrid(
            columns = GridCells.Fixed(2),
            modifier = Modifier.weight(1f).fillMaxWidth(),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 46.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            if (list.notice != null) {
                item(span = { GridItemSpan(maxLineSpan) }) {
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
                item(span = { GridItemSpan(maxLineSpan) }) {
                    Column {
                        ErrorBanner(list.error)
                        Spacer(Modifier.height(6.dp))
                        XButton(L("重试", "Retry"), onClick = { controller.refreshList() }, primary = false, enabled = !list.loading)
                    }
                }
            }
            if (list.actionError != null) {
                item(span = { GridItemSpan(maxLineSpan) }) {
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
            item(key = "search", span = { GridItemSpan(maxLineSpan) }) {
                AppSearch(query) { query = it }
            }
            if (categories.isNotEmpty()) {
                item(key = "categories", span = { GridItemSpan(maxLineSpan) }) {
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
            }
            if (list.loading && !list.loaded && list.apps.isEmpty()) {
                item(span = { GridItemSpan(maxLineSpan) }) { AppProgress(L("加载应用列表…", "Loading apps…")) }
            } else if (filtered.isEmpty()) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    AppEmptyState(
                        if (list.loaded) L("没有匹配的应用", "No matching apps") else L("尚未加载", "Not loaded yet"),
                        if (list.loaded) L("可刷新列表或更换搜索词。", "Refresh the list or try another search.")
                        else L("点击刷新读取节点应用。", "Refresh to load apps from this node."),
                    )
                }
            }
            items(filtered, key = { it.key }) { app ->
                AppCard(
                    app = app,
                    locale = locale,
                    busyThis = list.busyKey == app.key,
                    enabled = session != null && !busy,
                    onOpen = { onOpenApp(app.key) },
                    onDetails = { controller.clearActionError(); detailKey = app.key },
                    onToggle = { controller.toggleApp(app.key) },
                )
            }
            if (list.diagnostics.isNotEmpty()) {
                item(span = { GridItemSpan(maxLineSpan) }) {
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
                                Text(item.path.ifBlank { item.key.orEmpty() }, color = c.muted, style = MaterialTheme.typography.labelSmall)
                                Text(item.message, color = c.text, fontSize = 12.sp)
                                Spacer(Modifier.height(4.dp))
                            }
                        }
                    }
                }
            }
            item(span = { GridItemSpan(maxLineSpan) }) {
                Text(
                    L(
                        "关闭应用只释放手机视图并撤销该应用会话，不会停止节点应用；停止应用会停止节点上的运行时。",
                        "Closing releases the phone view and its session. Stopping also stops the app on the node.",
                    ),
                    color = c.tertiary, style = MaterialTheme.typography.labelSmall,
                )
            }
        }
    }
}

@Composable
private fun AppCard(
    app: AppSummary,
    locale: String,
    busyThis: Boolean,
    enabled: Boolean,
    onOpen: () -> Unit,
    onDetails: () -> Unit,
    onToggle: () -> Unit,
) {
    val c = LocalXColors.current
    val zh = locale != "en"
    val name = app.localizedName(locale).ifBlank { app.key }
    val shape = RoundedCornerShape(UiRadius.md + 4.dp)
    var menu by remember { mutableStateOf(false) }
    Box(Modifier.fillMaxWidth().clip(shape).background(c.surface).border(UiRadius.hairline, c.border, shape)) {
        Column(Modifier.fillMaxWidth().clickable(enabled = enabled, role = Role.Button, onClick = onOpen).padding(14.dp)) {
            AppIcon(icon = app.icon, size = 52.dp, appKey = app.key, logo = app.logo)
            Spacer(Modifier.height(14.dp))
            Text(name, color = c.text, style = appText(15f, 1.35f, FontWeight.SemiBold), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Spacer(Modifier.height(5.dp))
            AppStatus(app, locale)
        }
        Box(Modifier.align(Alignment.TopEnd).size(48.dp), contentAlignment = Alignment.Center) {
            if (busyThis) {
                CircularProgressIndicator(Modifier.size(20.dp), color = c.blue, strokeWidth = 2.dp)
            } else {
                XInlineIconButton(Icons.Outlined.MoreHoriz, if (zh) "$name，更多操作" else "More actions for $name", { menu = true })
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }, containerColor = c.surface) {
                    DropdownMenuItem(
                        text = { Text(if (zh) "详情" else "Details", color = c.text) },
                        leadingIcon = { Icon(Icons.Outlined.Info, null, tint = c.secondary) },
                        onClick = { menu = false; onDetails() },
                    )
                    val tint = if (!enabled) c.caption else if (app.isRunning) c.red else c.text
                    DropdownMenuItem(
                        text = { Text(app.toggleLabel(zh), color = tint) },
                        leadingIcon = { Icon(if (app.isRunning) Icons.Outlined.StopCircle else Icons.Outlined.PlayCircle, null, tint = tint) },
                        enabled = enabled,
                        onClick = { menu = false; onToggle() },
                    )
                }
            }
        }
    }
}

private fun AppSummary.toggleLabel(zh: Boolean): String = when {
    isRunning -> if (zh) "停止" else "Stop"
    else -> if (zh) "启动" else "Start"
}

@Composable
private fun AppStatus(app: AppSummary, locale: String, detail: Boolean = false) {
    val c = LocalXColors.current
    val statusColor = when (app.status) {
        "running" -> c.green
        "error" -> c.red
        else -> c.tertiary
    }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
        Box(Modifier.size(if (detail) 7.dp else 6.dp).background(statusColor, CircleShape))
        Text(appStatusLabel(app.status, locale), color = if (detail) c.secondary else statusColor,
            style = if (detail) MaterialTheme.typography.bodySmall else MaterialTheme.typography.labelSmall, maxLines = 1, overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f, fill = false))
        if (detail && app.builtin) {
            Text(if (locale == "en") "Built-in" else "内置", color = c.tertiary, style = MaterialTheme.typography.labelSmall,
                modifier = Modifier.background(c.bgSoft, CircleShape).padding(horizontal = 6.dp, vertical = 2.dp))
        } else if (!detail && app.isDev) {
            Text("DEV", color = c.amber, style = appText(9f, 1.3f, FontWeight.Bold),
                modifier = Modifier.background(c.amber.copy(alpha = 0.12f), CircleShape).padding(horizontal = 5.dp, vertical = 1.dp))
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AppDetailSheet(
    app: AppSummary,
    enabled: Boolean,
    busy: Boolean,
    actionError: String?,
    onDismiss: () -> Unit,
    onOpen: () -> Unit,
    onToggle: () -> Unit,
    onExport: () -> Unit,
    onUninstall: (Boolean) -> Unit,
) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    val zh = locale != "en"
    var confirmUninstall by remember { mutableStateOf(false) }
    if (confirmUninstall) {
        XDialogShell(
            title = if (zh) "卸载应用" else "Uninstall app",
            onDismiss = { confirmUninstall = false },
            actions = {
                XDialogActionButton(text = if (zh) "取消" else "Cancel", onClick = { confirmUninstall = false })
                XDialogActionButton(text = if (zh) "保留数据卸载" else "Uninstall, keep data", primary = false, onClick = {
                    confirmUninstall = false
                    onUninstall(false)
                })
                XDialogActionButton(text = if (zh) "连同数据卸载" else "Uninstall and delete data", danger = true, onClick = {
                    confirmUninstall = false
                    onUninstall(true)
                })
            },
        ) {
            Text(
                if (zh) "卸载会移除节点上的应用文件；选择「连同数据卸载」还会永久删除该应用数据，且无法恢复。"
                else "Uninstalling removes the app files on the node. “Delete data” also permanently removes the app's data.",
                color = c.secondary,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }
    ModalBottomSheet(onDismissRequest = onDismiss, containerColor = c.bg, contentColor = c.text) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                AppIcon(icon = app.icon, size = 60.dp, appKey = app.key, logo = app.logo)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(app.localizedName(locale).ifBlank { app.key }, color = c.text, style = MaterialTheme.typography.headlineSmall)
                    AppStatus(app, locale, detail = true)
                }
            }
            val description = app.localizedDescription(locale)
            if (description.isNotBlank()) Text(description, color = c.secondary, style = MaterialTheme.typography.bodyMedium)
            Column(Modifier.fillMaxWidth().background(c.bgSoft, RoundedCornerShape(UiRadius.md))) {
                if (app.version.isNotBlank()) AppInfoRow(if (zh) "版本" else "Version", "v${app.version}")
                if (!app.category.isNullOrBlank()) AppInfoRow(if (zh) "分类" else "Category", appCategoryLabel(app.category, locale))
                AppInfoRow(if (zh) "标识" else "Identifier", app.key)
            }
            ErrorBanner(app.error)
            if (app.diagnostics.isNotEmpty()) XNoticeBanner(app.diagnostics.joinToString(" · "), tone = NoticeTone.Warn)
            ErrorBanner(actionError)
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                XButton(if (zh) "打开" else "Open", onOpen, enabled = enabled)
                XButton(app.toggleLabel(zh), onToggle, primary = false, danger = app.isRunning, enabled = enabled)
                if (busy) CircularProgressIndicator(Modifier.size(20.dp), color = c.blue, strokeWidth = 2.dp)
            }
            if (!app.builtin) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    XButton(
                        if (zh) "导出 zip" else "Export zip",
                        onClick = onExport,
                        primary = false,
                        enabled = enabled,
                    )
                    XButton(
                        if (zh) "卸载" else "Uninstall",
                        onClick = { confirmUninstall = true },
                        primary = false,
                        danger = true,
                        enabled = enabled,
                    )
                }
            } else {
                Text(
                    if (zh) "内置应用不可卸载。" else "Built-in apps cannot be uninstalled.",
                    color = c.tertiary,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
    }
}

@Composable
private fun AppInfoRow(label: String, value: String) {
    val c = LocalXColors.current
    Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 11.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(label, color = c.tertiary, style = appText(13f, 1.4f))
        Text(value, color = c.text, style = appText(13f, 1.4f), modifier = Modifier.weight(1f), textAlign = TextAlign.End)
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
    val title = when (state) {
        is AppViewerState.Opening -> state.appName ?: state.appKey
        is AppViewerState.Closing -> state.appName ?: state.appKey
        is AppViewerState.Failed -> state.appName ?: state.appKey ?: L("应用", "App")
        is AppViewerState.Showing -> state.appName
        AppViewerState.Closed -> return
    }
    BackHandler { if (state !is AppViewerState.Closing) onBack() }
    Column(Modifier.fillMaxSize().background(c.bg).imePadding().navigationBarsPadding()) {
        Row(
            Modifier.fillMaxWidth().statusBarsPadding().heightIn(min = 52.dp).padding(horizontal = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            XInlineIconButton(Icons.AutoMirrored.Outlined.KeyboardArrowLeft, L("关闭应用", "Close app"), onBack,
                enabled = state !is AppViewerState.Closing, tint = c.secondary, iconSize = 24.dp)
            Text(title, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium, color = c.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (state is AppViewerState.Showing) {
                XInlineIconButton(Icons.Outlined.Refresh, L("刷新应用", "Refresh app"), controller::refreshActiveApp, tint = c.secondary)
            }
        }
        when (state) {
            is AppViewerState.Opening -> AppProgress(L("正在打开应用…", "Opening app…"))
            is AppViewerState.Closing -> AppProgress(L("正在关闭应用…", "Closing app…"))
            is AppViewerState.Failed -> {
                Column(
                    Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(24.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    AppEmptyState(L("应用打开失败", "Could not open app"), state.message, failed = true)
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        XButton(L("关闭", "Close"), onClick = onBack, primary = false)
                        XButton(L("重试", "Retry"), onClick = controller::retryFailed)
                    }
                }
            }
            is AppViewerState.Showing -> {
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
            AppViewerState.Closed -> Unit
        }
    }
}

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
                        val hostPort = AppWebTls.hostPort(error.url)
                        val pinnedPem = container.nodeManager.info.value?.trustedCertPem
                        val decision = if (hostPort == null) {
                            AppWebTls.Decision.Cancel
                        } else {
                            AppWebTls.decision(hostPort.first, hostPort.second, state.origin, pinnedPem)
                        }
                        when (decision) {
                            AppWebTls.Decision.EvaluatePin -> {
                                val presented = error.certificate?.let(AppWebTls::sslCertificateX509)
                                if (presented != null && !pinnedPem.isNullOrBlank() && AppWebTls.pinMatches(pinnedPem, presented)) {
                                    handler.proceed()
                                } else {
                                    handler.cancel()
                                    if (sslNotified.compareAndSet(false, true)) {
                                        controller.onWebSslError(
                                            state.openId,
                                            "节点证书与当前会话钉扎不匹配。请重新连接节点后再打开应用。",
                                        )
                                    }
                                }
                            }
                            AppWebTls.Decision.SystemDefault -> {
                                handler.cancel()
                                if (sslNotified.compareAndSet(false, true)) {
                                    controller.onWebSslError(state.openId)
                                }
                            }
                            AppWebTls.Decision.Cancel -> {
                                handler.cancel()
                                if (sslNotified.compareAndSet(false, true)) {
                                    controller.onWebSslError(state.openId, "应用页面证书主机与节点地址不一致。")
                                }
                            }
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
                        result.confirm()
                        return true
                    }

                    override fun onJsConfirm(view: WebView, url: String?, message: String?, result: JsResult): Boolean {
                        result.cancel()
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

    }
}
