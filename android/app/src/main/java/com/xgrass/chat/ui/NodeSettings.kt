package com.xgrass.chat.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.google.gson.JsonObject
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.AppearanceDefaults
import com.xgrass.chat.data.ChatController
import com.xgrass.chat.data.Json
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.data.VoiceEnsure
import com.xgrass.chat.data.bool
import com.xgrass.chat.data.str
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.NoticeBanner
import com.xgrass.chat.ui.components.XCardRowDivider
import com.xgrass.chat.ui.components.showAppToast
import com.xgrass.chat.domain.VoiceCatalog
import com.xgrass.chat.domain.VoicePrefs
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
        onError: () -> Unit = {},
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
                onError()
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

@Composable
internal fun SearchPage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val state = rememberNodeSettings(container, session)
    val c = LocalXColors.current
    var confirmClear by remember { mutableStateOf(false) }
    var apiKey by remember { mutableStateOf("") }
    var keyFocused by remember { mutableStateOf(false) }
    SettingsSubScaffold("搜索", session, onBack) {
        state.Content { raw ->
            val provider = raw.str("webSearchProvider").ifEmpty { "off" }
            val mode = raw.str("webSearchMode").ifEmpty { "balanced" }
            val hasKey = raw.bool("webSearchHasKey")
            fun commitKey() {
                val trimmed = apiKey.trim()
                if (trimmed.isEmpty() || state.busy) return
                state.save(searchSettingsPatch(provider, mode, trimmed), message = "密钥已保存") { apiKey = "" }
            }
            Text("模型用这里的服务搜索公开网页。密钥只存在节点，不会发给模型。", color = c.secondary, style = MaterialTheme.typography.bodySmall)
            SettingsGroup {
                SelectRow("搜索服务", listOf("off" to "关闭", "bocha" to "博查", "brave" to "Brave", "deepseek" to "DeepSeek", "duckduckgo" to "DuckDuckGo"), provider, !state.busy) {
                    state.save(searchSettingsPatch(it, mode, apiKey)) { apiKey = "" }
                }
                if (provider != "off") {
                    XCardRowDivider(14.dp)
                    SelectRow(
                        "搜索档位",
                        listOf("speed" to "speed · 速度优先", "balanced" to "balanced · 均衡（默认）", "quality" to "quality · 质量优先"),
                        mode,
                        !state.busy,
                        hint = "speed 只问第一个服务；balanced 失败才换下一个，并跟抓前两条正文；quality 合并多个服务，跟抓前四条。",
                    ) {
                        state.save(searchSettingsPatch(provider, it))
                    }
                    if (provider == "duckduckgo") {
                        Text(
                            "DuckDuckGo 不需要密钥。它没有官方搜索接口，验证页或国内网络都可能导致搜不到。",
                            color = c.tertiary,
                            style = MaterialTheme.typography.bodySmall,
                            modifier = Modifier.padding(start = 14.dp, end = 14.dp, bottom = 12.dp),
                        )
                    } else {
                        XCardRowDivider(14.dp)
                        Column(Modifier.padding(horizontal = 14.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text("API 密钥", color = c.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
                            if (provider == "deepseek") {
                                Text(
                                    "使用 DeepSeek 官方 Search / Fetch。密钥只存在节点，不会发给模型。",
                                    color = c.tertiary,
                                    style = MaterialTheme.typography.bodySmall,
                                )
                            }
                            XTextField(
                                value = apiKey,
                                onValueChange = { apiKey = it },
                                placeholder = if (hasKey) "已保存，输入新密钥后自动更新" else "输入密钥",
                                password = true,
                                enabled = !state.busy,
                                modifier = Modifier.fillMaxWidth(),
                                imeAction = ImeAction.Done,
                                onImeAction = { commitKey() },
                                onFocusChanged = { focused ->
                                    if (keyFocused && !focused) commitKey()
                                    keyFocused = focused
                                },
                            )
                            Text(
                                if (hasKey) "已保存密钥；留空保持不变。" else "尚未配置密钥。",
                                color = c.tertiary,
                                style = MaterialTheme.typography.bodySmall,
                            )
                        }
                    }
                }
                if (hasKey) {
                    XCardRowDivider(14.dp)
                    RowAction("清除密钥", danger = true, enabled = !state.busy) { confirmClear = true }
                }
            }
            if (confirmClear) {
                ConfirmDialog("清除搜索密钥？", "将明确清除节点保存的联网搜索 API Key。", "清除", danger = true,
                    onConfirm = {
                        confirmClear = false
                        state.save(Json.obj("webSearchClearKey" to true), message = "密钥已清除") { apiKey = "" }
                    }, onDismiss = { confirmClear = false })
            }
        }
    }
}

@Composable
private fun RowAction(label: String, danger: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
    val c = LocalXColors.current
    Text(
        label,
        color = if (!enabled) c.caption else if (danger) c.red else c.blue,
        style = MaterialTheme.typography.bodyMedium,
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = enabled, onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 14.dp),
    )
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
        "compact",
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
        "final",
    ),
)

@Composable
internal fun VoicePage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val prefs by container.settingsRepository.voicePrefs.collectAsState()
    val scope = rememberCoroutineScope()
    val en = LocalAppLocale.current == "en"
    var busy by remember { mutableStateOf(false) }
    fun save(next: VoicePrefs) {
        if (next == prefs) return
        container.settingsRepository.setVoicePrefs(next)
        val start = next.modelsToStart(prefs)
        if (!start.autoTts && !start.autoAsr) return
        val api = container.chatController.currentApi() ?: return
        busy = true
        scope.launch {
            try {
                VoiceEnsure.autoStart(api, start, en)
            } finally {
                busy = false
            }
        }
    }
    SettingsSubScaffold("语音助手", session, onBack) {
        SettingsPageScroll {
            Text(
                "语音助手只保存在这台设备上，不会同步到其他客户端。",
                color = LocalXColors.current.tertiary,
                style = XType.caption(),
                modifier = Modifier.padding(horizontal = 4.dp, vertical = 4.dp),
            )
            SettingsGroup {
                SectionSwitchRow(
                    "自动朗读回复",
                    "助手回复完成后，自动用所选 TTS 模型朗读。",
                    prefs.autoTts,
                    enabled = !busy,
                ) { save(prefs.copy(autoTts = it)) }
                XCardRowDivider(14.dp)
                SelectRow(
                    "使用 TTS 模型",
                    VoiceCatalog.ttsIds.map { it to VoiceCatalog.ttsLabel(it) },
                    prefs.ttsModel,
                    !busy,
                    hint = "手动朗读和自动朗读都使用这个模型，在节点上运行。",
                ) { save(prefs.copy(ttsModel = it)) }
            }
            SettingsGroup {
                SectionSwitchRow(
                    "自动语音识别",
                    "连接节点后提前启动所选 ASR 模型。关闭则在按住说话时再启动。",
                    prefs.autoAsr,
                    enabled = !busy,
                ) { save(prefs.copy(autoAsr = it)) }
                XCardRowDivider(14.dp)
                SelectRow(
                    "使用 ASR 模型",
                    VoiceCatalog.asrIds.map { it to VoiceCatalog.asrLabel(it) },
                    prefs.asrModel,
                    !busy,
                    hint = "语音输入使用这个模型识别，在节点上运行。",
                ) { save(prefs.copy(asrModel = it)) }
                XCardRowDivider(14.dp)
                SelectRow(
                    "停止识别后自动发送",
                    listOf("true" to "自动发送", "false" to "仅填入输入框"),
                    if (prefs.autoAsrSend) "true" else "false",
                    !busy,
                    hint = "结束语音输入后，把识别结果作为消息发出。",
                ) { save(prefs.copy(autoAsrSend = it == "true")) }
            }
        }
    }
}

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
                XCardRowDivider(14.dp)
                SelectRow(
                    "允许无限思考",
                    listOf("true" to "允许", "false" to "不允许"),
                    if (raw.bool("allowUnlimitedThinking", true)) "true" else "false",
                    !state.busy,
                    hint = "放开思考时长上限，由模型自行安排超长推理；不会因过长而中断本轮另开一轮。明显的重复循环仍会中断。",
                ) { next ->
                    state.save(Json.obj("allowUnlimitedThinking" to (next == "true")), appearance = true)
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

@Composable
internal fun ProxyPage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val state = rememberNodeSettings(container, session)
    val c = LocalXColors.current
    val context = LocalContext.current
    val saved = state.settings?.str("httpProxy").orEmpty().trim()
    var enabled by remember { mutableStateOf(saved.isNotEmpty()) }
    var address by remember { mutableStateOf(saved) }
    var addressFocused by remember { mutableStateOf(false) }
    LaunchedEffect(saved) {
        enabled = saved.isNotEmpty()
        if (saved.isNotEmpty()) address = saved
    }
    fun persist(nextEnabled: Boolean, nextAddress: String) {
        val trimmed = nextAddress.trim()
        if (nextEnabled && trimmed.isEmpty()) {
            showAppToast(context, "启用代理时请填写地址。")
            return
        }
        val value = if (nextEnabled) trimmed else ""
        if (value == saved) return
        state.save(
            Json.obj("httpProxy" to value),
            message = if (value.isEmpty()) "已恢复直连" else "已保存节点代理",
            onSaved = {
                val stored = it.str("httpProxy", value).trim()
                enabled = stored.isNotEmpty()
                if (stored.isNotEmpty()) address = stored
            },
            onError = {
                enabled = saved.isNotEmpty()
                if (saved.isNotEmpty()) address = saved
            },
        )
    }
    fun commitAddress() {
        if (!enabled) return
        persist(true, address)
    }
    SettingsSubScaffold("代理", session, onBack) {
        state.Content {
            Text("配置的是节点访问外网时使用的 HTTP 代理，不会修改手机的网络设置。", color = c.secondary, style = MaterialTheme.typography.bodySmall)
            SettingsGroup {
                SectionSwitchRow(
                    "启用代理",
                    "模型请求、联网搜索和模型列表共用这个代理；沙箱里的命令不经过它。",
                    enabled,
                    enabled = !state.busy,
                ) { next ->
                    enabled = next
                    if (next) {
                        if (address.trim().isNotEmpty()) persist(true, address)
                    } else {
                        persist(false, address)
                    }
                }
            }
            SettingsGroup {
                Column(Modifier.padding(horizontal = 14.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("代理地址", color = c.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
                    XTextField(
                        value = address,
                        onValueChange = { address = it },
                        placeholder = "http://127.0.0.1:7890",
                        enabled = enabled && !state.busy,
                        modifier = Modifier.fillMaxWidth(),
                        keyboardType = KeyboardType.Uri,
                        imeAction = ImeAction.Done,
                        onImeAction = { commitAddress() },
                        onFocusChanged = { focused ->
                            if (addressFocused && !focused) commitAddress()
                            addressFocused = focused
                        },
                    )
                    Text("支持 http:// 和 socks5://。", color = c.tertiary, style = MaterialTheme.typography.bodySmall)
                }
            }
            Text(
                "国内访问 DuckDuckGo 或部分推理网关时填写；关闭表示直连。进程环境里的 HTTP_PROXY 只在从未设置过代理时作为缺省。",
                color = c.tertiary,
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
}
