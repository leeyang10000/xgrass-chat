package com.xgrass.chat.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.google.gson.JsonObject
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.AppearanceDefaults
import com.xgrass.chat.data.ChatController
import com.xgrass.chat.data.Json
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.data.bool
import com.xgrass.chat.data.str
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.NoticeBanner
import com.xgrass.chat.ui.components.XCardRowDivider
import com.xgrass.chat.ui.components.XNoticeBanner
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

private class NodeSettingsState(private val container: AppContainer, private val scope: CoroutineScope) {
    var settings by mutableStateOf<JsonObject?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    var notice by mutableStateOf<String?>(null)
        private set

    suspend fun load() {
        settings = null
        error = null
        notice = null
        try {
            settings = container.settingsRepository.getSettings()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            error = e.message ?: "加载设置失败"
        }
    }

    fun reload() {
        if (!busy) scope.launch { load() }
    }

    fun save(
        patch: JsonObject,
        appearance: Boolean = false,
        updateMeta: Boolean = false,
        message: String = "已保存",
        onSaved: (JsonObject) -> Unit = {},
    ) {
        if (busy) return
        val previous = settings ?: return
        busy = true
        error = null
        notice = null
        scope.launch {
            try {
                val repo = container.settingsRepository
                val response = if (appearance) repo.applyAppearance(patch) else repo.applySettings(patch)
                val updated = mergeNodeSettings(previous, patch, response)
                settings = updated
                onSaved(updated)
                notice = message
                if (updateMeta) refreshMeta(container)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                error = e.message ?: "保存失败"
            } finally {
                busy = false
            }
        }
    }
}

// Older nodes may return only the fields that changed. Never cache a write-only key in the view snapshot.
internal fun mergeNodeSettings(previous: JsonObject, patch: JsonObject, response: JsonObject): JsonObject {
    val next = previous.deepCopy()
    for ((key, value) in patch.entrySet()) {
        when (key) {
            "webSearchApiKey" -> next.addProperty("webSearchHasKey", true)
            "webSearchClearKey" -> next.addProperty("webSearchHasKey", false)
            else -> next.add(key, value)
        }
    }
    for ((key, value) in response.entrySet()) next.add(key, value)
    next.remove("webSearchApiKey")
    next.remove("webSearchClearKey")
    return next
}

@Composable
private fun rememberNodeSettings(container: AppContainer, session: SessionInfo?): NodeSettingsState {
    val scope = rememberCoroutineScope()
    val state = remember(container, session?.generation) { NodeSettingsState(container, scope) }
    LaunchedEffect(state) { state.load() }
    return state
}

@Composable
private fun NodeSettingsState.Content(content: @Composable (JsonObject) -> Unit) {
    val snapshot = settings
    if (snapshot == null) {
        LoadingPane(error, ::reload)
    } else {
        SettingsPageScroll {
            NoticeBanner(notice)
            ErrorBanner(error)
            content(snapshot)
        }
    }
}

@Composable
private fun SelectRow(
    label: String,
    options: List<Pair<String, String>>,
    value: String,
    enabled: Boolean,
    hint: String? = null,
    onSelect: (String) -> Unit,
) {
    SettingsSelectRow(title = label, hint = hint, options = options, value = value, enabled = enabled, onSelect = onSelect)
}

internal fun searchSettingsPatch(provider: String, mode: String, key: String? = null): JsonObject =
    Json.obj("webSearchProvider" to provider, "webSearchMode" to mode).apply {
        if (provider != "duckduckgo" && provider != "off" && !key.isNullOrBlank()) addProperty("webSearchApiKey", key.trim())
    }

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun SearchPage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val state = rememberNodeSettings(container, session)
    val c = LocalXColors.current
    var confirmClear by remember { mutableStateOf(false) }
    SettingsSubScaffold("搜索", session, onBack) {
        state.Content { raw ->
            val provider = raw.str("webSearchProvider").ifEmpty { "off" }
            val mode = raw.str("webSearchMode").ifEmpty { "balanced" }
            val hasKey = raw.bool("webSearchHasKey")
            var apiKey by remember(provider) { mutableStateOf("") }
            Text("模型用这里的服务搜索公开网页。密钥只存在节点，不会发给模型。", color = c.secondary, style = MaterialTheme.typography.bodySmall)
            SettingsGroup {
                SelectRow("搜索服务", listOf("off" to "关闭", "bocha" to "博查", "brave" to "Brave", "deepseek" to "DeepSeek", "duckduckgo" to "DuckDuckGo"), provider, !state.busy) {
                    state.save(searchSettingsPatch(it, mode))
                }
            }
            if (provider != "off") {
                SettingsGroup {
                    SelectRow(
                        "搜索档位",
                        listOf("speed" to "speed · 速度优先", "balanced" to "balanced · 均衡（默认）", "quality" to "quality · 质量优先"),
                        mode,
                        !state.busy,
                        hint = "speed 只问第一个服务；balanced 失败才换下一个；quality 合并多个服务。",
                    ) {
                        state.save(searchSettingsPatch(provider, it))
                    }
                }
                if (provider == "duckduckgo") {
                    XNoticeBanner("DuckDuckGo 不需要 API Key。")
                } else {
                    FieldLabel("API Key")
                    XTextField(value = apiKey, onValueChange = { apiKey = it }, placeholder = if (hasKey) "已配置，留空不变" else "输入 API Key",
                        password = true, enabled = !state.busy, modifier = Modifier.fillMaxWidth())
                    XNoticeBanner(if (hasKey) "已配置密钥；留空保持不变" else "尚未配置密钥")
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        XButton("保存", onClick = { state.save(searchSettingsPatch(provider, mode, apiKey)) { apiKey = "" } },
                            enabled = !state.busy && apiKey.isNotBlank())
                        if (hasKey) XButton("清除密钥", onClick = { confirmClear = true }, primary = false, danger = true, enabled = !state.busy)
                    }
                    if (confirmClear) {
                        ConfirmDialog("清除搜索密钥？", "将明确清除节点保存的联网搜索 API Key。", "清除", danger = true,
                            onConfirm = {
                                confirmClear = false
                                state.save(Json.obj("webSearchClearKey" to true)) { apiKey = "" }
                            }, onDismiss = { confirmClear = false })
                    }
                }
            }
            XButton("刷新", onClick = state::reload, primary = false, enabled = !state.busy)
        }
    }
}

private data class GeneralChoice(
    val key: String,
    val label: String,
    val hint: String,
    val options: List<Pair<String, String>>,
    val fallback: String = options.first().first,
)

private val generalChoices = listOf(
    GeneralChoice(
        "busySend", "繁忙时的发送行为",
        "智能体运行时，发送按钮按这里的选项执行。",
        listOf("queue" to "排队发送", "now" to "立即发送"),
    ),
    GeneralChoice(
        "afterDispatch", "分发完任务后",
        "选择主智能体派发任务后的行为：等待子智能体完成后由主智能体给出简短结论，或立即把输入框交还给你。",
        listOf("continue" to "继续", "wait" to "等待"),
        "continue",
    ),
    GeneralChoice(
        "multiTask", "多任务处理",
        "选择派发任务的执行方式：并行时不同子智能体同时工作；串行时一次只执行一个任务，其余排队等候。",
        listOf("serial" to "串行", "parallel" to "并行"),
        "parallel",
    ),
    GeneralChoice(
        "onCrashTasks", "应用异常退出后的未完成任务",
        "应用异常退出后，启动时如何处理仍标记为运行中的任务。",
        listOf("stop" to "停止", "continue" to "继续"),
    ),
    GeneralChoice(
        "onInterrupt", "中断任务",
        "主智能体中断任务时，是让子智能体收尾，还是立即停止。",
        listOf("stop" to "立即停止", "message" to "告知停止"),
    ),
    GeneralChoice(
        "imageRead", "读取图片方式",
        "直接读把图片随消息一起发给模型；工具读只给文件路径，模型需要时再调用 read_image。",
        listOf("tool" to "工具读", "direct" to "直接读"),
    ),
    GeneralChoice(
        "transcriptView", "工作步骤展示",
        "选择希望看到多少工具调用细节",
        listOf("compact" to "简洁", "standard" to "标准", "detailed" to "详细", "verbose" to "完全展开"),
        "standard",
    ),
    GeneralChoice(
        "collapseTiming", "工作步骤收起时机",
        "选择何时自动收起工作步骤",
        listOf("completion" to "回答结束后", "next-input" to "下次有新消息时"),
    ),
    GeneralChoice(
        "foldedReplies", "收起后显示的回复",
        "工作步骤收起后，保留哪些助手回复",
        listOf("all" to "全部回复", "final" to "仅最终回答"),
    ),
)

@Composable
internal fun GeneralPage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val state = rememberNodeSettings(container, session)
    val c = LocalXColors.current
    var confirmDanger by remember { mutableStateOf(false) }
    var busySend by remember { mutableStateOf(container.store.getPref(ChatController.KEY_BUSY_SEND, AppearanceDefaults.BUSY_SEND)) }
    SettingsSubScaffold("通用", session, onBack) {
        state.Content { raw ->
            SettingsGroup {
                Column(Modifier.padding(horizontal = 14.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("工作区", color = c.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
                    Text("工作目录", color = c.text, style = MaterialTheme.typography.bodySmall)
                    XTextField(
                        value = raw.str("workdir").ifBlank { "~/.xgrass-chat/workspace" },
                        onValueChange = {},
                        enabled = false,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Text("工作目录暂不支持修改。", color = c.tertiary, style = MaterialTheme.typography.bodySmall)
                }
            }
            SettingsGroup {
                generalChoices.forEachIndexed { index, field ->
                    if (index > 0) XCardRowDivider(14.dp)
                    val selected = if (field.key == "busySend") busySend else raw.str(field.key).ifEmpty { field.fallback }
                    SelectRow(field.label, field.options, selected, !state.busy, hint = field.hint) { next ->
                        if (field.key == "busySend") {
                            container.store.setPref(ChatController.KEY_BUSY_SEND, next)
                            busySend = next
                        }
                        state.save(Json.obj(field.key to next), appearance = true)
                    }
                }
                XCardRowDivider(14.dp)
                SelectRow(
                    "代码块默认折叠",
                    listOf("true" to "默认折叠", "false" to "默认展开"),
                    if (raw.bool("codeBlockCollapsed", true)) "true" else "false",
                    !state.busy,
                    hint = "新代码块先收起，可逐块展开",
                ) { next ->
                    state.save(Json.obj("codeBlockCollapsed" to (next == "true")), appearance = true)
                }
            }
            SettingsGroup {
                SelectRow(
                    "访问模式",
                    listOf("read-only" to "仅可查看", "workspace-write" to "工作区内修改", "danger-full-access" to "完全权限"),
                    raw.str("permission").ifEmpty { "workspace-write" },
                    !state.busy,
                    hint = "控制智能体可以读取和修改哪些文件，对之后运行立即生效。",
                ) { next ->
                    if (next == "danger-full-access") confirmDanger = true
                    else state.save(Json.obj("permission" to next), updateMeta = true)
                }
            }
            Text("桌面自启与截图快捷键不适用于 Android，已隐藏。", color = c.tertiary, style = MaterialTheme.typography.labelSmall)
        }
    }
    if (confirmDanger) {
        ConfirmDialog("放宽节点权限？", "「完全访问」允许节点上的智能体读写工作区之外的文件并执行更高权限操作。请确认你信任当前任务与节点。",
            "确认放开", danger = true, onConfirm = {
                confirmDanger = false
                state.save(Json.obj("permission" to "danger-full-access"), updateMeta = true)
            }, onDismiss = { confirmDanger = false })
    }
}

private enum class ProxyConfirmation { Discard, Clear }

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun ProxyPage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val state = rememberNodeSettings(container, session)
    val c = LocalXColors.current
    val saved = state.settings?.str("httpProxy").orEmpty().trim()
    var draft by remember(saved) { mutableStateOf(saved) }
    val dirty = draft.trim() != saved
    var confirmation by remember { mutableStateOf<ProxyConfirmation?>(null) }
    fun save(value: String) {
        val trimmed = value.trim()
        state.save(Json.obj("httpProxy" to trimmed), message = if (trimmed.isEmpty()) "已恢复直连" else "已保存节点代理") {
            draft = it.str("httpProxy", trimmed).trim()
        }
    }
    fun goBack() {
        if (dirty) confirmation = ProxyConfirmation.Discard else onBack()
    }
    SettingsSubScaffold("代理", session, ::goBack) {
        state.Content {
            Text("配置的是节点访问外网时使用的 HTTP 代理，不会修改手机的网络设置。", color = c.secondary, style = MaterialTheme.typography.bodySmall)
            XNoticeBanner(if (saved.isEmpty()) "当前：直连（未使用代理）" else "当前已保存代理：$saved")
            FieldLabel("代理地址", "例如 http://127.0.0.1:7890；留空表示直连")
            XTextField(value = draft, onValueChange = { draft = it }, placeholder = "http://host:port", enabled = !state.busy,
                modifier = Modifier.fillMaxWidth(), keyboardType = KeyboardType.Uri)
            if (dirty) Text("有未保存的更改，返回前会确认放弃。", color = c.amber, style = MaterialTheme.typography.bodySmall)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                XButton(if (state.busy) "保存中…" else "保存代理", onClick = {
                    if (draft.isBlank()) confirmation = ProxyConfirmation.Clear else save(draft)
                }, enabled = !state.busy && dirty)
                XButton("清空并使用直连", onClick = {
                    if (saved.isNotEmpty()) confirmation = ProxyConfirmation.Clear else draft = ""
                }, primary = false, danger = true, enabled = !state.busy && (saved.isNotEmpty() || draft.isNotEmpty()))
            }
            XButton("重置为已保存值", onClick = { draft = saved }, primary = false, enabled = dirty && !state.busy)
        }
    }
    when (confirmation) {
        ProxyConfirmation.Discard -> ConfirmDialog("放弃未保存的更改？", "返回将丢弃当前输入，不会修改节点代理。", "放弃",
            onConfirm = { confirmation = null; onBack() }, onDismiss = { confirmation = null })
        ProxyConfirmation.Clear -> ConfirmDialog("清空代理并恢复直连？", "将清除节点保存的代理设置，节点之后直接访问网络。", "清空并直连",
            danger = true, onConfirm = { confirmation = null; save("") }, onDismiss = { confirmation = null })
        null -> Unit
    }
}
