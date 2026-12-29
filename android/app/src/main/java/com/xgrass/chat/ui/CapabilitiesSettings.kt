package com.xgrass.chat.ui

import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import android.provider.OpenableColumns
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
import androidx.compose.material.icons.outlined.Add
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.google.gson.JsonArray
import com.google.gson.JsonObject
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.HarnessApi
import com.xgrass.chat.data.HarnessError
import com.xgrass.chat.data.Json
import com.xgrass.chat.data.NodeMeta
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.data.arr
import com.xgrass.chat.data.bool
import com.xgrass.chat.data.obj
import com.xgrass.chat.data.objects
import com.xgrass.chat.data.str
import com.xgrass.chat.data.strList
import com.xgrass.chat.data.strOrNull
import com.xgrass.chat.data.strings
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.NoticeTone
import com.xgrass.chat.ui.components.XCardRowDivider
import com.xgrass.chat.ui.components.XDialogActionButton
import com.xgrass.chat.ui.components.XDialogShell
import com.xgrass.chat.ui.components.XGroupTitle
import com.xgrass.chat.ui.components.XNoticeBanner
import com.xgrass.chat.ui.components.showAppToast
import kotlinx.coroutines.launch

// ------------------------------------------------------------------ 浏览器

@Composable
internal fun BrowserPage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var loading by remember { mutableStateOf(true) }
    var loadError by remember { mutableStateOf<String?>(null) }
    var settings by remember { mutableStateOf(JsonObject()) }
    var pathDraft by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var confirmClear by remember { mutableStateOf(false) }
    var confirmDiscard by remember { mutableStateOf(false) }
    val savedPath = settings.str("browserExecutablePath", "").trim()
    val dirty = pathDraft.trim() != savedPath

    suspend fun load() {
        loading = true; loadError = null
        try {
            val raw = container.settingsRepository.getSettings()
            settings = raw
            pathDraft = raw.str("browserExecutablePath", "")
        } catch (e: Throwable) {
            loadError = e.message ?: "加载设置失败"
        } finally {
            loading = false
        }
    }
    LaunchedEffect(session?.generation) { load() }

    fun save(patch: JsonObject) {
        if (busy) return
        busy = true
        val previous = settings
        scope.launch {
            try {
                val saved = container.settingsRepository.applySettings(patch)
                settings = mergeNodeSettings(previous, patch, saved)
                if (patch.has("browserExecutablePath")) {
                    pathDraft = settings.str("browserExecutablePath")
                }
                showAppToast(context, "已保存")
            } catch (e: Throwable) {
                settings = previous
                showAppToast(context, e.message ?: "保存失败，已回滚")
            } finally {
                busy = false
            }
        }
    }
    fun goBack() {
        if (dirty) confirmDiscard = true else onBack()
    }

    SettingsSubScaffold("浏览器", session, ::goBack) {
        if (loading || loadError != null) {
            LoadingPane(loadError) { scope.launch { load() } }
            return@SettingsSubScaffold
        }
        val status = settings.obj("browserStatus")
        SettingsPageScroll {
            XGroupTitle("节点浏览器状态")
            if (status != null) {
                SettingsGroup {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        val ready = status.bool("ready")
                        val state = status.str("state", "unknown")
                        Text((if (ready) "可用" else "不可用") + " · $state" + (status.strOrNull("brand")?.let { " · $it" } ?: ""),
                            color = if (ready) c.green else c.warn, style = MaterialTheme.typography.bodySmall)
                        status.strOrNull("reason")?.takeIf { it.isNotBlank() }?.let {
                            Text("受限原因：$it", color = c.warn, style = MaterialTheme.typography.bodySmall)
                        }
                        status.strOrNull("executablePath")?.takeIf { it.isNotBlank() }?.let {
                            Text("引擎：$it", color = c.secondary, style = MaterialTheme.typography.bodySmall)
                        }
                        status.strOrNull("headlessNote")?.takeIf { it.isNotBlank() }?.let {
                            Text(it, color = c.secondary, style = MaterialTheme.typography.bodySmall)
                        }
                        if (status.bool("busy")) Text("浏览器资料当前正被任务占用。", color = c.secondary, style = MaterialTheme.typography.bodySmall)
                        if (settings.bool("browserRestartRequired")) Text("已保存的路径或无头模式与正在运行的引擎不同，需要重启任务/节点后生效。", color = c.warn, style = MaterialTheme.typography.bodySmall)
                    }
                }
            } else {
                XNoticeBanner("节点未返回浏览器状态。")
            }
            SettingsGroup {
                SectionSwitchRow("启用工作子智能体浏览器", "浏览器运行在节点机器上，不在手机上运行", settings.bool("browserEnabled"), enabled = !busy) {
                    save(Json.obj("browserEnabled" to it))
                }
                if (settings.bool("browserEnabled")) {
                    XCardRowDivider(14.dp)
                    SettingsSelectRow(
                        title = "网页操作授权",
                        hint = "总是允许：直接导航和操作网页，不弹窗。询问用户：操作前按站点询问。",
                        options = listOf("always" to "总是允许", "ask" to "询问用户"),
                        value = settings.str("browserAutoApprove").ifEmpty { "always" },
                        enabled = !busy,
                        onSelect = { save(Json.obj("browserAutoApprove" to it)) },
                    )
                    val origins = settings.strList("browserAlwaysAllowOrigins")
                    if (origins.isNotEmpty()) {
                        Text(
                            "已记住来源：${origins.joinToString(", ")}",
                            color = c.muted,
                            style = MaterialTheme.typography.labelSmall,
                            modifier = Modifier.padding(start = 14.dp, end = 14.dp, bottom = 10.dp),
                        )
                    }
                    XCardRowDivider(14.dp)
                    SectionSwitchRow("无头模式", "在节点上无窗口运行浏览器", settings.bool("browserHeadless", true), enabled = !busy) {
                        save(Json.obj("browserHeadless" to it))
                    }
                    XCardRowDivider(14.dp)
                    SectionSwitchRow("保留登录状态", "在节点浏览器资料中保存登录 Cookie", settings.bool("browserPersistLogin", true), enabled = !busy) {
                        save(Json.obj("browserPersistLogin" to it))
                    }
                }
            }
            XGroupTitle("引擎与资料")
            FieldLabel("浏览器引擎路径", "节点上的可执行文件路径；留空自动检测")
            XTextField(value = pathDraft, onValueChange = { pathDraft = it }, placeholder = "自动检测", enabled = !busy,
                modifier = Modifier.fillMaxWidth(), keyboardType = KeyboardType.Uri, imeAction = ImeAction.Done)
            XButton("保存引擎路径", onClick = { save(Json.obj("browserExecutablePath" to pathDraft.trim())) }, primary = false, enabled = !busy && dirty)
            XButton("清理浏览器资料", onClick = { confirmClear = true }, primary = false, danger = true, enabled = !busy)
            Text("清除节点上浏览器资料的 Cookie、缓存与登录状态；正在运行的任务可能占用资料。", color = c.muted, style = MaterialTheme.typography.bodySmall)
        }
    }
    if (confirmClear) {
        ConfirmDialog(
            title = "清理节点浏览器资料？", text = "将清除节点浏览器保存的 Cookie、登录状态与缓存。",
            confirmLabel = "清理", danger = true,
            onConfirm = {
                confirmClear = false
                if (busy) return@ConfirmDialog
                busy = true
                scope.launch {
                    try {
                        val saved = container.settingsRepository.clearBrowserProfile()
                        settings = mergeNodeSettings(settings, JsonObject(), saved)
                        showAppToast(context, "已清理浏览器资料")
                    } catch (e: Throwable) {
                        showAppToast(context, e.message ?: "清理失败")
                    } finally { busy = false }
                }
            },
            onDismiss = { confirmClear = false },
        )
    }
    if (confirmDiscard) {
        ConfirmDialog(
            title = "放弃未保存的更改？", text = "浏览器引擎路径尚未保存。",
            confirmLabel = "放弃", danger = true,
            onConfirm = { confirmDiscard = false; onBack() },
            onDismiss = { confirmDiscard = false },
        )
    }
}

// ------------------------------------------------------------------ 桌面

@Composable
internal fun DesktopPage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var loading by remember { mutableStateOf(true) }
    var loadError by remember { mutableStateOf<String?>(null) }
    var settings by remember { mutableStateOf(JsonObject()) }
    var cuaStatus by remember { mutableStateOf<JsonObject?>(null) }
    var busy by remember { mutableStateOf(false) }
    var confirmRevoke by remember { mutableStateOf(false) }
    var confirmSystemInput by remember { mutableStateOf(false) }

    suspend fun load() {
        loading = true; loadError = null
        try {
            val raw = container.settingsRepository.getSettings()
            settings = raw
            cuaStatus = raw.obj("cuaStatus")
        } catch (e: Throwable) {
            loadError = e.message ?: "加载设置失败"
        } finally { loading = false }
    }
    LaunchedEffect(session?.generation) { load() }

    fun save(patch: JsonObject) {
        if (busy) return
        busy = true
        val previous = settings
        scope.launch {
            try {
                val saved = container.settingsRepository.applySettings(patch)
                settings = mergeNodeSettings(previous, patch, saved)
                saved.obj("cuaStatus")?.let { cuaStatus = it }
                showAppToast(context, "已保存")
                refreshMeta(container)
            } catch (e: Throwable) {
                settings = previous
                showAppToast(context, e.message ?: "保存失败，已回滚")
            } finally { busy = false }
        }
    }

    SettingsSubScaffold("桌面", session, onBack) {
        if (loading || loadError != null) {
            LoadingPane(loadError) { scope.launch { load() } }
            return@SettingsSubScaffold
        }
        SettingsPageScroll {
            Text("桌面控制（CUA）在节点机器上操作应用与系统输入，手机上不运行本地 CUA。", color = c.muted, style = MaterialTheme.typography.bodySmall)
            XGroupTitle("节点桌面控制状态")
            val status = cuaStatus
            Column(
                Modifier.fillMaxWidth().background(c.surface, RoundedCornerShape(16.dp))
                    .border(UiRadius.hairline, c.border, RoundedCornerShape(16.dp)).padding(12.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                if (status == null) {
                    Text("尚未检测。点击下方「检查授权」。", color = c.muted, style = MaterialTheme.typography.bodySmall)
                } else {
                    val ready = status.bool("ready")
                    Text(
                        (if (ready) "可用" else "不可用") + " · ${status.str("state", "unknown")}" +
                            (status.strOrNull("version")?.let { " · v$it" } ?: "") +
                            (status.strOrNull("platform")?.let { " · $it" } ?: ""),
                        color = if (ready) c.green else c.warn, style = MaterialTheme.typography.bodySmall,
                    )
                    status.strOrNull("reason")?.takeIf { it.isNotBlank() }?.let {
                        Text("受限原因：$it", color = c.warn, style = MaterialTheme.typography.bodySmall)
                    }
                    for (note in status.strList("notes").filter { it.isNotBlank() }) {
                        Text(note, color = c.muted, style = MaterialTheme.typography.bodySmall)
                    }
                }
                val allowed = settings.strList("cuaAlwaysAllowApps")
                if (allowed.isNotEmpty()) Text("已允许应用：${allowed.joinToString(", ")}", color = c.muted, style = MaterialTheme.typography.bodySmall)
            }
            SettingsGroup {
                SectionSwitchRow("启用桌面控制", "允许任务在节点桌面操作应用", settings.bool("cuaEnabled"), enabled = !busy) { next ->
                    save(Json.obj("cuaEnabled" to next))
                }
                if (settings.bool("cuaEnabled")) {
                    XCardRowDivider(14.dp)
                    SettingsSelectRow(
                        title = "桌面操作授权",
                        hint = "询问用户（默认）：首次操作未记住的应用时弹窗。总是允许：不再弹窗。",
                        options = listOf("ask" to "询问用户", "always" to "总是允许"),
                        value = settings.str("cuaAutoApprove").ifEmpty { "ask" },
                        enabled = !busy,
                        onSelect = { save(Json.obj("cuaAutoApprove" to it)) },
                    )
                    XCardRowDivider(14.dp)
                    SectionSwitchRow("允许系统级输入", "允许节点控制键盘、鼠标等系统输入（更高权限）", settings.bool("cuaAllowSystemInput"), enabled = !busy) { next ->
                        if (next) confirmSystemInput = true else save(Json.obj("cuaAllowSystemInput" to false))
                    }
                }
            }
            Row(Modifier.fillMaxWidth()) {
                XButton("检查授权", onClick = {
                    if (busy) return@XButton
                    busy = true
                    scope.launch {
                        try {
                            val result = container.settingsRepository.checkCua()
                            cuaStatus = result
                            showAppToast(context, "已检查节点桌面授权状态")
                        } catch (e: com.xgrass.chat.data.HarnessError) {
                            if (e.status == 404) {
                                runCatching { container.settingsRepository.getSettings() }.onSuccess { raw ->
                                    settings = raw; cuaStatus = raw.obj("cuaStatus")
                                    showAppToast(context, "已读取节点缓存的桌面状态")
                                }.onFailure { showAppToast(context, it.message ?: "检查失败") }
                            } else showAppToast(context, e.message ?: "检查失败")
                        } catch (e: Throwable) {
                            showAppToast(context, e.message ?: "检查失败")
                        } finally { busy = false }
                    }
                }, primary = false, enabled = !busy)
                Spacer(Modifier.width(8.dp))
                XButton("撤销授权", onClick = { confirmRevoke = true }, primary = false, danger = true, enabled = !busy)
            }
            Text("撤销授权会清除节点上已记住的桌面应用许可，但不更改当前启用开关。", color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 16.dp))
            Spacer(Modifier.height(24.dp))
        }
    }
    if (confirmSystemInput) {
        ConfirmDialog(
            title = "允许节点系统级输入？",
            text = "系统级输入允许节点桌面控制键盘与鼠标，能操作本机任意应用。请确认你信任该节点与正在运行的任务。",
            confirmLabel = "允许", danger = true,
            onConfirm = { confirmSystemInput = false; save(Json.obj("cuaAllowSystemInput" to true)) },
            onDismiss = { confirmSystemInput = false },
        )
    }
    if (confirmRevoke) {
        ConfirmDialog(
            title = "撤销节点桌面授权？", text = "将清除节点记住的桌面应用与系统输入许可。",
            confirmLabel = "撤销", danger = true,
            onConfirm = {
                confirmRevoke = false
                if (busy) return@ConfirmDialog
                busy = true
                scope.launch {
                    try {
                        val result = container.settingsRepository.revokeCua()
                        cuaStatus = result
                        showAppToast(context, "已撤销授权")
                        runCatching { container.settingsRepository.getSettings() }.onSuccess {
                            settings = it
                            cuaStatus = it.obj("cuaStatus") ?: result
                        }
                    } catch (e: Throwable) {
                        showAppToast(context, e.message ?: "撤销失败")
                    } finally { busy = false }
                }
            },
            onDismiss = { confirmRevoke = false },
        )
    }
}

// ------------------------------------------------------------------ 技能

private data class SkillItem(
    val name: String,
    val description: String,
    val source: String,
    val appName: String?,
    val disabled: Boolean,
    val path: String,
)

private data class SkillImportFile(
    val name: String,
    val bytes: ByteArray,
)

private fun skillFolderName(filePath: String): String {
    val parts = filePath.split('/', '\\').filter { it.isNotBlank() }
    val last = parts.lastOrNull() ?: filePath
    return if (last.equals("SKILL.md", ignoreCase = true) && parts.size > 1) parts[parts.size - 2] else last
}

private fun isMarkdownSkillFile(name: String): Boolean {
    val lower = name.lowercase()
    return lower.endsWith(".md") || lower.endsWith(".markdown")
}

private fun skillImportMessage(imported: List<String>, skipped: List<String>): String {
    val base = "已导入 ${imported.size} 个技能"
    return if (skipped.isEmpty()) base else "$base · 已跳过已存在的 ${skipped.joinToString(", ")}"
}

private fun uriDisplayName(context: android.content.Context, uri: android.net.Uri): String {
    context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
        if (cursor.moveToFirst()) {
            val name = cursor.getString(0)
            if (!name.isNullOrBlank()) return name
        }
    }
    return uri.lastPathSegment?.substringAfterLast('/') ?: "skill"
}

@Composable
internal fun SkillsPage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var loading by remember { mutableStateOf(true) }
    var loadError by remember { mutableStateOf<String?>(null) }
    var meta by remember { mutableStateOf<JsonObject?>(null) }
    var busy by remember { mutableStateOf(false) }
    var importOpen by remember { mutableStateOf(false) }
    var importSource by remember { mutableStateOf("") }
    var importFile by remember { mutableStateOf<SkillImportFile?>(null) }

    fun applyMeta(hostRaw: JsonObject) {
        meta = hostRaw
        runCatching { container.nodeManager.updateMeta(HarnessApi.validateMeta(hostRaw)) }
    }

    fun closeImport() {
        if (busy) return
        importOpen = false
        importSource = ""
        importFile = null
    }

    val pickImport = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        try {
            val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                ?: throw IllegalArgumentException("无法读取文件")
            val name = uriDisplayName(context, uri)
            if (!isMarkdownSkillFile(name)) {
                container.settingsRepository.validateSkillZipSize(bytes.size)?.let { throw HarnessError(it) }
            }
            importFile = SkillImportFile(name, bytes)
        } catch (e: Throwable) {
            showAppToast(context, e.message ?: "无法读取文件")
        }
    }

    suspend fun load() {
        loading = true; loadError = null
        try {
            val raw = container.settingsRepository.getMeta()
            meta = raw
            container.nodeManager.updateMeta(HarnessApi.validateMeta(raw))
        } catch (e: Throwable) {
            loadError = e.message ?: "加载技能失败"
        } finally { loading = false }
    }
    LaunchedEffect(session?.generation) { load() }

    fun submitImport() {
        if (busy) return
        val file = importFile
        val source = importSource.trim()
        if (file == null && source.isEmpty()) {
            showAppToast(context, "请上传 zip / Markdown，或粘贴安装命令。")
            return
        }
        busy = true
        scope.launch {
            try {
                val result = when {
                    file != null && isMarkdownSkillFile(file.name) ->
                        container.settingsRepository.importSkillMarkdown(file.bytes.toString(Charsets.UTF_8), file.name)
                    file != null -> container.settingsRepository.importSkillZip(file.bytes, file.name)
                    else -> container.settingsRepository.importSkillSource(source)
                }
                applyMeta(result.meta.raw)
                showAppToast(context, skillImportMessage(result.imported, result.skipped))
                importOpen = false
                importSource = ""
                importFile = null
            } catch (e: Throwable) {
                showAppToast(context, e.message ?: "导入失败")
            } finally { busy = false }
        }
    }

    fun toggle(skill: SkillItem) {
        if (busy) return
        busy = true
        val disable = !skill.disabled
        scope.launch {
            try {
                val updated = container.settingsRepository.toggleSkill(skill.name, disable)
                applyMeta(updated.raw)
            } catch (e: Throwable) {
                showAppToast(context, e.message ?: "切换失败")
            } finally { busy = false }
        }
    }

    SettingsSubScaffold("技能", session, onBack) {
        if (loading || loadError != null) {
            LoadingPane(loadError) { scope.launch { load() } }
            return@SettingsSubScaffold
        }
        val raw = meta ?: JsonObject()
        val skills = raw.arr("skills").objects().map { o ->
            SkillItem(
                name = o.str("name"),
                description = o.str("description"),
                source = o.str("source", "workspace").ifEmpty { "workspace" },
                appName = o.strOrNull("appName") ?: o.strOrNull("appKey"),
                disabled = o.bool("disableModelInvocation"),
                path = o.str("path"),
            )
        }
        val diagnostics = raw.arr("skillDiagnostics").objects()
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(vertical = 8.dp)) {
            Text(
                "工作区 .xgrass-chat/skills 下的 SKILL.md。模型按目录按需加载；可导入 zip / Markdown，或粘贴 npx skills add 命令，也可对模型隐藏。",
                color = c.muted,
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
            )
            XButton(
                "导入技能",
                onClick = { importOpen = true },
                enabled = !busy,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            )
            SettingsGroup(Modifier.padding(horizontal = 16.dp, vertical = 6.dp)) {
                if (skills.isEmpty() && diagnostics.isEmpty()) {
                    Text(
                        "还没有技能。导入 zip / Markdown 或粘贴 npx skills add 命令，或把 SKILL.md 放进 .xgrass-chat/skills。",
                        color = c.muted,
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.padding(14.dp),
                    )
                }
                skills.forEachIndexed { index, skill ->
                    if (index > 0) XCardRowDivider(14.dp)
                    val readOnly = skill.source == "builtin" || skill.source == "app"
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                            Text(skill.name, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
                            if (skill.source == "app") {
                                Text("来自应用 ${skill.appName.orEmpty()}", color = c.tertiary, style = MaterialTheme.typography.labelSmall)
                            } else if (skill.source == "builtin") {
                                Text("内置", color = c.tertiary, style = MaterialTheme.typography.labelSmall)
                            }
                            if (skill.description.isNotBlank()) Text(skill.description, color = c.secondary, style = MaterialTheme.typography.bodySmall)
                            if (skill.path.isNotBlank()) Text("来源: ${skill.path}", color = c.caption, style = MaterialTheme.typography.labelSmall)
                        }
                        if (readOnly) {
                            Text(
                                if (skill.source == "app") "只读" else "只读（内置）",
                                color = c.tertiary,
                                style = MaterialTheme.typography.labelSmall,
                            )
                        } else {
                            Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                Text(
                                    if (skill.disabled) "仅用户" else "模型可用",
                                    color = if (skill.disabled) c.tertiary else c.secondary,
                                    style = MaterialTheme.typography.labelSmall,
                                )
                                XButton(
                                    if (skill.disabled) "对模型显示" else "对模型隐藏",
                                    onClick = { toggle(skill) },
                                    enabled = !busy,
                                    primary = false,
                                )
                            }
                        }
                    }
                }
                diagnostics.forEachIndexed { index, diagnostic ->
                    if (skills.isNotEmpty() || index > 0) XCardRowDivider(14.dp)
                    val path = diagnostic.str("path")
                    Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                        Text("${skillFolderName(path)}  SKILL.md 无法解析", style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
                        Text(diagnostic.str("message"), color = c.secondary, style = MaterialTheme.typography.bodySmall)
                        if (path.isNotBlank()) Text(path, color = c.caption, style = MaterialTheme.typography.labelSmall)
                    }
                }
            }
        }
    }
    if (importOpen) {
        XDialogShell(
            title = "导入技能",
            onDismiss = { closeImport() },
            onClose = { closeImport() },
            dismissOnClickOutside = !busy,
            actions = {
                XDialogActionButton("取消", onClick = { closeImport() }, enabled = !busy)
                XDialogActionButton(if (busy) "导入中…" else "导入", onClick = { submitImport() }, primary = true, enabled = !busy)
            },
        ) {
            Text(
                "上传包含 SKILL.md 的 zip 包、单个 Markdown 文件，或粘贴 npx skills add 命令 / SKILL.md 内容。",
                color = c.secondary,
                style = MaterialTheme.typography.bodySmall,
            )
            val fileShape = RoundedCornerShape(10.dp)
            Box(
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = 44.dp)
                    .background(c.bgSoft, fileShape)
                    .border(0.5.dp, c.borderStrong, fileShape)
                    .clickable(enabled = !busy) { pickImport.launch("*/*") }
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    importFile?.let { "已选择 ${it.name}" } ?: "选择 zip 或 Markdown",
                    color = c.text,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            if (importFile != null) {
                XButton("移除", onClick = { importFile = null }, enabled = !busy, primary = false)
            }
            Text("安装命令或 Markdown", color = c.secondary, style = MaterialTheme.typography.bodySmall)
            XTextField(
                value = importSource,
                onValueChange = { importSource = it },
                placeholder = "npx skills add gamedev-skills/awesome-gamedev-agent-skills -y",
                enabled = !busy && importFile == null,
                singleLine = false,
                modifier = Modifier.fillMaxWidth(),
                minHeight = 88.dp,
            )
        }
    }
}

// ------------------------------------------------------------------ MCP

private data class McpItem(
    val name: String,
    val transport: String,
    val enabled: Boolean,
    val source: String,
    val appName: String?,
    val command: String,
    val args: List<String>,
    val cwd: String,
    val env: List<Pair<String, String?>>,
    val url: String,
    val headers: List<Pair<String, String?>>,
    val error: String?,
)

private data class McpDraft(
    val originalName: String?,
    val name: String,
    val transport: String,
    val enabled: Boolean,
    val command: String,
    val argsLines: String,
    val cwd: String,
    val envLines: String,
    val url: String,
    val headersLines: String,
    val saving: Boolean = false,
    val error: String? = null,
)

private fun parseKv(lines: String, delimiter: Char): JsonArray {
    val array = JsonArray()
    for (raw in lines.lines()) {
        val line = raw.trim()
        if (line.isEmpty()) continue
        val idx = line.indexOf(delimiter)
        if (idx <= 0) continue
        val key = line.substring(0, idx).trim()
        val value = line.substring(idx + 1).trim()
        if (key.isEmpty()) continue
        array.add(Json.obj("key" to key, "value" to value))
    }
    return array
}

@Composable
internal fun McpPage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var loading by remember { mutableStateOf(true) }
    var loadError by remember { mutableStateOf<String?>(null) }
    var meta by remember { mutableStateOf<JsonObject?>(null) }
    var editing by remember { mutableStateOf<McpDraft?>(null) }
    var busy by remember { mutableStateOf(false) }
    var deleteTarget by remember { mutableStateOf<McpItem?>(null) }

    suspend fun load() {
        loading = true; loadError = null
        try {
            val raw = container.settingsRepository.getMeta()
            meta = raw
            container.nodeManager.updateMeta(HarnessApi.validateMeta(raw))
        } catch (e: Throwable) {
            loadError = e.message ?: "加载 MCP 失败"
        } finally { loading = false }
    }
    LaunchedEffect(session?.generation) { load() }

    fun applyMeta(hostRaw: JsonObject) {
        meta = hostRaw
        runCatching { container.nodeManager.updateMeta(HarnessApi.validateMeta(hostRaw)) }
    }

    fun toggle(item: McpItem) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                val updated = container.settingsRepository.toggleMcp(item.name, !item.enabled)
                applyMeta(updated.raw)
                showAppToast(context, if (item.enabled) "已停用 ${item.name}" else "已启用 ${item.name}")
            } catch (e: Throwable) {
                showAppToast(context, e.message ?: "切换失败")
            } finally { busy = false }
        }
    }

    fun save(draft: McpDraft) {
        val name = draft.name.trim()
        if (name.isEmpty()) { editing = draft.copy(error = "请填写名称"); return }
        val body = Json.obj(
            "name" to name,
            "transport" to draft.transport,
            "enabled" to draft.enabled,
        )
        if (draft.transport == "stdio") {
            val command = draft.command.trim()
            if (command.isEmpty()) { editing = draft.copy(error = "请填写启动命令"); return }
            body.addProperty("command", command)
            val args = JsonArray()
            draft.argsLines.lines().map { it.trim() }.filter { it.isNotEmpty() }.forEach { args.add(it) }
            if (args.size() > 0) body.add("args", args)
            if (draft.cwd.trim().isNotEmpty()) body.addProperty("cwd", draft.cwd.trim())
            val env = parseKv(draft.envLines, '=')
            if (env.size() > 0) body.add("env", env)
        } else {
            val url = draft.url.trim()
            if (url.isEmpty()) { editing = draft.copy(error = "请填写服务地址"); return }
            body.addProperty("url", url)
            val headers = parseKv(draft.headersLines, ':')
            if (headers.size() > 0) body.add("headers", headers)
        }
        editing = draft.copy(saving = true, error = null)
        scope.launch {
            try {
                val updated = container.settingsRepository.saveMcp(body)
                applyMeta(updated.raw)
                editing = null
                showAppToast(context, "已保存 MCP 服务器 $name")
            } catch (e: Throwable) {
                editing = editing?.copy(saving = false)
                showAppToast(context, e.message ?: "保存失败")
            }
        }
    }

    val currentDraft = editing
    if (currentDraft != null) {
        McpEditorPage(
            draft = currentDraft,
            onChange = { editing = it },
            onBack = { editing = null },
            onSave = { save(it) },
        )
        return
    }

    SettingsSubScaffold("MCP", session, onBack) {
        if (loading || loadError != null) {
            LoadingPane(loadError) { scope.launch { load() } }
            return@SettingsSubScaffold
        }
        val raw = meta ?: JsonObject()
        val mcp = raw.obj("mcp") ?: JsonObject()
        val servers = mcp.arr("servers").objects().map { o ->
            McpItem(
                name = o.str("name"),
                transport = o.str("transport", "stdio").ifEmpty { "stdio" },
                enabled = o.bool("enabled", true),
                source = o.str("source", "config").ifEmpty { "config" },
                appName = o.strOrNull("appName") ?: o.strOrNull("appKey"),
                command = o.str("command"),
                args = o.strList("args"),
                cwd = o.str("cwd"),
                env = o.arr("env").objects().map { it.str("key") to (it.strOrNull("value") ?: if (it.bool("hasValue")) "••••••" else "") },
                url = o.str("url"),
                headers = o.arr("headers").objects().map { it.str("key") to (it.strOrNull("value") ?: if (it.bool("hasValue")) "••••••" else "") },
                error = o.strOrNull("error"),
            )
        }
        val tools = mcp.strList("tools")
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(vertical = 8.dp)) {
            Text("MCP 配置在节点上；应用提供的服务器为只读，不会打开节点远端目录。", color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp))
            mcp.strOrNull("configPath")?.takeIf { it.isNotBlank() }?.let {
                Text("配置文件（仅显示）：$it", color = c.muted, fontSize = 11.sp, modifier = Modifier.padding(horizontal = 16.dp, vertical = 2.dp))
            }
            val mcpConfigError = mcp.strOrNull("error")?.takeIf { it.isNotBlank() }
            if (mcpConfigError != null) {
                XNoticeBanner("MCP 配置错误：$mcpConfigError", Modifier.padding(16.dp), NoticeTone.Warn)
            }
            Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("MCP 服务器", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                Row(
                    Modifier
                        .heightIn(min = 48.dp)
                        .clickable(enabled = !busy) {
                            editing = McpDraft(null, "", "stdio", true, "", "", "", "", "", "")
                        }
                        .padding(horizontal = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    androidx.compose.material3.Icon(
                        androidx.compose.material.icons.Icons.Outlined.Add,
                        contentDescription = null,
                        tint = if (busy) c.caption else c.blue,
                        modifier = Modifier.size(18.dp),
                    )
                    Spacer(Modifier.width(4.dp))
                    Text("添加服务器", color = if (busy) c.caption else c.blue, style = XType.base(13f, 1.4f, FontWeight.Medium))
                }
            }
            SettingsGroup(Modifier.padding(horizontal = 16.dp)) {
                if (servers.isEmpty()) Text("暂无 MCP 服务器", color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(14.dp))
                servers.forEachIndexed { index, item ->
                    if (index > 0) XCardRowDivider(14.dp)
                    val readOnly = item.source == "app"
                    Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp)) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Column(Modifier.weight(1f)) {
                                Text(item.name, style = MaterialTheme.typography.titleSmall)
                                val source = if (readOnly) "应用只读 · ${item.appName.orEmpty()}" else "配置"
                                Text("$source · ${item.transport}", color = c.tertiary, style = MaterialTheme.typography.labelSmall)
                            }
                            if (readOnly) {
                                Text(if (item.enabled) "已启用" else "已停用", color = c.muted, style = MaterialTheme.typography.bodySmall)
                            } else {
                                XSwitch(checked = item.enabled, onCheckedChange = { toggle(item) }, enabled = !busy)
                            }
                        }
                        Text(if (item.transport == "stdio") (listOf(item.command) + item.args).joinToString(" ") else item.url,
                            color = c.secondary, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        if (item.error != null) Text("错误：${item.error}", color = c.red, style = MaterialTheme.typography.bodySmall)
                        if (!item.enabled && !readOnly) Text("已停用", color = c.warn, style = MaterialTheme.typography.labelSmall)
                        if (!readOnly) {
                            Row {
                                SettingsAction("编辑", enabled = !busy) {
                                    editing = McpDraft(
                                        originalName = item.name, name = item.name, transport = item.transport, enabled = item.enabled,
                                        command = item.command, argsLines = item.args.joinToString("\n"), cwd = item.cwd,
                                        envLines = item.env.joinToString("\n") { (k, v) -> if (v.isNullOrBlank()) "$k=" else "$k=$v" },
                                        url = item.url, headersLines = item.headers.joinToString("\n") { (k, v) -> "$k: ${v.orEmpty()}" },
                                    )
                                }
                                SettingsAction("删除", enabled = !busy, danger = true) { deleteTarget = item }
                            }
                        }
                    }
                }
            }
            if (tools.isNotEmpty()) {
                Column(Modifier.padding(16.dp)) {
                    XGroupTitle("已暴露工具（${tools.size}）")
                    SettingsGroup { Text(tools.joinToString(", "), modifier = Modifier.padding(14.dp), color = c.secondary, style = MaterialTheme.typography.bodySmall) }
                }
            }
            Spacer(Modifier.height(24.dp))
        }
    }

    deleteTarget?.let { item ->
        ConfirmDialog(
            title = "删除 MCP 服务器「${item.name}」？",
            text = "将从节点配置中移除该服务器及其参数/环境变量/请求头。",
            confirmLabel = "删除", danger = true,
            onConfirm = {
                deleteTarget = null
                if (busy) return@ConfirmDialog
                busy = true
                scope.launch {
                    try {
                        val updated = container.settingsRepository.deleteMcp(item.name)
                        applyMeta(updated.raw)
                        showAppToast(context, "已删除 ${item.name}")
                    } catch (e: Throwable) {
                        showAppToast(context, e.message ?: "删除失败")
                    } finally { busy = false }
                }
            },
            onDismiss = { deleteTarget = null },
        )
    }
}

@Composable
private fun McpEditorPage(
    draft: McpDraft,
    onChange: (McpDraft) -> Unit,
    onBack: () -> Unit,
    onSave: (McpDraft) -> Unit,
) {
    val c = LocalXColors.current
    var confirmDiscard by remember { mutableStateOf(false) }
    val nameFocus = remember { FocusRequester() }
    val primaryFocus = remember { FocusRequester() }
    val cwdFocus = remember { FocusRequester() }
    val initial = remember(draft.originalName) {
        draft.copy(saving = false, error = null)
    }
    val dirty = draft.copy(saving = false, error = null) != initial
    fun requestBack() {
        if (draft.saving) return
        if (dirty) confirmDiscard = true else onBack()
    }
    BackHandler { requestBack() }
    Column(Modifier.fillMaxSize().background(c.bg).imePadding().navigationBarsPadding()) {
        TopBar(
            title = if (draft.originalName == null) "添加 MCP 服务器" else "编辑 MCP 服务器",
            subtitle = "正在配置：${draft.name.ifBlank { "新服务器" }}",
            onBack = { requestBack() },
            actions = {
                Text("保存", color = if (draft.saving) c.muted else c.blue, fontWeight = FontWeight.Medium, modifier = Modifier.clickable(enabled = !draft.saving) { onSave(draft) }.padding(12.dp))
            },
        )
        DividerLine()
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
            FieldLabel("名称")
            XTextField(
                value = draft.name, onValueChange = { onChange(draft.copy(name = it, error = null)) },
                placeholder = "server-name", enabled = !draft.saving, modifier = Modifier.fillMaxWidth(),
                imeAction = ImeAction.Next,
                onImeAction = { primaryFocus.requestFocus() },
                focusRequester = nameFocus,
            )
            Spacer(Modifier.height(12.dp))
            SettingsSelectRow(
                title = "传输方式",
                options = listOf("stdio" to "stdio", "http" to "HTTP", "sse" to "SSE"),
                value = draft.transport,
                enabled = !draft.saving,
                onSelect = { onChange(draft.copy(transport = it, error = null)) },
            )
            Spacer(Modifier.height(12.dp))
            if (draft.transport == "stdio") {
                FieldLabel("启动命令")
                XTextField(
                    value = draft.command, onValueChange = { onChange(draft.copy(command = it, error = null)) },
                    placeholder = "npx", enabled = !draft.saving, modifier = Modifier.fillMaxWidth(),
                    imeAction = ImeAction.Next,
                    onImeAction = { cwdFocus.requestFocus() },
                    focusRequester = primaryFocus,
                )
                Spacer(Modifier.height(10.dp))
                FieldLabel("参数", "每行一个参数")
                XTextField(
                    value = draft.argsLines, onValueChange = { onChange(draft.copy(argsLines = it)) },
                    placeholder = "-y\n@modelcontextprotocol/server-filesystem", enabled = !draft.saving,
                    modifier = Modifier.fillMaxWidth(), singleLine = false, minHeight = 76.dp,
                )
                Spacer(Modifier.height(10.dp))
                FieldLabel("工作目录（可选）")
                XTextField(
                    value = draft.cwd, onValueChange = { onChange(draft.copy(cwd = it)) },
                    placeholder = "/path/to/workdir", enabled = !draft.saving, modifier = Modifier.fillMaxWidth(),
                    keyboardType = KeyboardType.Uri,
                    imeAction = ImeAction.Done,
                    focusRequester = cwdFocus,
                )
                Spacer(Modifier.height(10.dp))
                FieldLabel("环境变量", "每行一个 KEY=VALUE")
                XTextField(
                    value = draft.envLines, onValueChange = { onChange(draft.copy(envLines = it)) },
                    placeholder = "API_KEY=...", enabled = !draft.saving, modifier = Modifier.fillMaxWidth(),
                    singleLine = false, minHeight = 76.dp,
                )
            } else {
                FieldLabel("服务地址")
                XTextField(
                    value = draft.url, onValueChange = { onChange(draft.copy(url = it, error = null)) },
                    placeholder = "https://example.com/mcp", enabled = !draft.saving, modifier = Modifier.fillMaxWidth(),
                    keyboardType = KeyboardType.Uri,
                    imeAction = ImeAction.Done,
                    focusRequester = primaryFocus,
                )
                Spacer(Modifier.height(10.dp))
                FieldLabel("请求头", "每行一个 Key: Value")
                XTextField(
                    value = draft.headersLines, onValueChange = { onChange(draft.copy(headersLines = it)) },
                    placeholder = "Authorization: Bearer ...", enabled = !draft.saving, modifier = Modifier.fillMaxWidth(),
                    singleLine = false, minHeight = 76.dp,
                )
            }
            Spacer(Modifier.height(10.dp))
            SectionSwitchRow("启用该服务器", checked = draft.enabled, onCheckedChange = { onChange(draft.copy(enabled = it)) }, enabled = !draft.saving)
            if (draft.error != null) ErrorBanner(draft.error, Modifier.padding(top = 6.dp))
            Spacer(Modifier.height(12.dp))
            XButton(if (draft.saving) "保存中…" else "保存", onClick = { onSave(draft) }, enabled = !draft.saving, modifier = Modifier.fillMaxWidth())
            Spacer(Modifier.height(24.dp))
        }
    }
    if (confirmDiscard) {
        ConfirmDialog(
            title = "放弃未保存的更改？", text = "当前 MCP 服务器配置尚未保存。",
            confirmLabel = "放弃", danger = true,
            onConfirm = { confirmDiscard = false; onBack() },
            onDismiss = { confirmDiscard = false },
        )
    }
}
