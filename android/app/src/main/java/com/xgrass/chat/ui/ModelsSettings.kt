package com.xgrass.chat.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material3.Icon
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.google.gson.JsonArray
import com.google.gson.JsonObject
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.CatalogProviderEntry
import com.xgrass.chat.data.HarnessApi
import com.xgrass.chat.data.Json
import com.xgrass.chat.data.ProviderCatalog
import com.xgrass.chat.data.ProviderModel
import com.xgrass.chat.data.ProviderView
import com.xgrass.chat.data.ProvidersPayload
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.data.arr
import com.xgrass.chat.data.bool
import com.xgrass.chat.data.intOrNull
import com.xgrass.chat.data.objects
import com.xgrass.chat.data.str
import com.xgrass.chat.data.strOrNull
import com.xgrass.chat.ui.components.XCardRowDivider
import com.xgrass.chat.ui.components.showAppToast
import kotlinx.coroutines.launch

private const val DEFAULT_CONTEXT_SIZE_K = 262
private const val CONTEXT_SIZE_K_MIN = 8
private const val CONTEXT_SIZE_K_MAX = 1024
private val THINKING_LEVELS = listOf("off", "minimal", "low", "medium", "high", "xhigh", "max")
private val LEVEL_LABELS = mapOf(
    "off" to "Off",
    "minimal" to "Minimal",
    "low" to "Low",
    "medium" to "Medium",
    "high" to "High",
    "xhigh" to "XHigh",
    "max" to "Max",
)
private val WORD_CASES = mapOf(
    "deepseek" to "DeepSeek",
    "minimax" to "MiniMax",
    "openai" to "OpenAI",
    "xai" to "xAI",
    "github" to "GitHub",
    "glm" to "GLM",
    "gpt" to "GPT",
    "ai" to "AI",
)

private data class WorkerRoute(val provider: String, val model: String, val thinking: String? = null) {
    val key: String get() = "$provider\u0000$model"
}

private data class CatalogRoute(val provider: ProviderView, val model: ProviderModel) {
    val key: String get() = "${provider.id}\u0000${model.id}"
}

private data class ProviderEditForm(
    val id: String?,
    val displayName: String,
    val baseUrl: String,
    val apiKey: String,
    val hasSavedKey: Boolean,
    val models: List<ProviderModel>,
    val source: String,
    val env: List<String> = emptyList(),
    val baseUrlEnv: List<String> = emptyList(),
    val retryMode: String? = null,
    val saving: Boolean = false,
    val fetching: Boolean = false,
    val error: String? = null,
    val envStatus: Map<String, Boolean> = emptyMap(),
    val isNew: Boolean = false,
)

private fun formFromCatalog(entry: CatalogProviderEntry, apiKey: String = "") = ProviderEditForm(
    id = entry.id,
    displayName = entry.displayName,
    baseUrl = "",
    apiKey = apiKey,
    hasSavedKey = false,
    models = emptyList(),
    source = "catalog",
    env = entry.env,
    baseUrlEnv = entry.baseUrlEnv,
    isNew = true,
)

private fun emptyCustomForm(apiKey: String = "") = ProviderEditForm(
    id = null, displayName = "", baseUrl = "", apiKey = apiKey, hasSavedKey = false,
    models = emptyList(), source = "custom", isNew = true,
)

@Composable
internal fun ModelsPage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var loading by remember { mutableStateOf(true) }
    var loadError by remember { mutableStateOf<String?>(null) }
    var payload by remember { mutableStateOf<ProvidersPayload?>(null) }
    var settings by remember { mutableStateOf(JsonObject()) }
    var busy by remember { mutableStateOf(false) }
    var addWorkerKey by remember { mutableStateOf("") }
    var editing by remember { mutableStateOf<ProviderEditForm?>(null) }
    var deleteTarget by remember { mutableStateOf<ProviderView?>(null) }

    suspend fun load() {
        loading = true; loadError = null
        try {
            val providers = container.settingsRepository.getProviders()
            val rawSettings = container.settingsRepository.getSettings()
            payload = providers
            settings = rawSettings
        } catch (e: Throwable) {
            loadError = e.message ?: "加载模型设置失败"
        } finally {
            loading = false
        }
    }
    LaunchedEffect(session?.generation) { load() }

    fun withBusy(block: suspend () -> Unit) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                block()
            } catch (e: Throwable) {
                showAppToast(context, e.message ?: "操作失败")
            } finally {
                busy = false
            }
        }
    }

    fun selectModel(provider: String, model: String) = withBusy {
        payload = container.settingsRepository.selectModel(provider, model)
        refreshMeta(container)
    }

    fun chooseThinking(effort: String?) = withBusy {
        val body = if (effort.isNullOrEmpty()) Json.obj("thinkingClear" to true) else Json.obj("thinking" to effort)
        settings = container.settingsRepository.applySettings(body)
        payload = container.settingsRepository.getProviders()
        refreshMeta(container)
    }

    fun saveWorkerModels(models: List<WorkerRoute>) = withBusy {
        payload = container.settingsRepository.setWorkerModels(workersJson(models))
        refreshMeta(container)
    }

    fun saveContext(patch: JsonObject) = withBusy {
        settings = container.settingsRepository.applySettings(patch)
        refreshMeta(container)
    }

    fun openEditor(provider: ProviderView?) {
        editing = if (provider == null) {
            val taken = payload?.providers.orEmpty().map { it.id }.toSet()
            val available = ProviderCatalog.available(taken)
            if (available.isNotEmpty()) formFromCatalog(available.first()) else emptyCustomForm()
        } else ProviderEditForm(
            id = provider.id, displayName = provider.displayName, baseUrl = provider.baseUrl,
            apiKey = "", hasSavedKey = provider.hasApiKey, models = provider.models,
            source = provider.source, env = provider.env, baseUrlEnv = provider.baseUrlEnv,
            retryMode = provider.retryMode, isNew = false,
        )
        if (provider != null && provider.env.isNotEmpty()) {
            scope.launch {
                runCatching { container.settingsRepository.envStatus(provider.env) }.onSuccess { status ->
                    editing = editing?.takeIf { it.id == provider.id }?.copy(envStatus = status)
                }
            }
        }
    }

    fun saveProvider(form: ProviderEditForm) {
        val name = form.displayName.trim()
        if (name.isEmpty()) { editing = form.copy(error = "请填写名称"); return }
        val base = form.baseUrl.trim()
        if (form.source == "custom" && base.isEmpty()) { editing = form.copy(error = "请填写接口地址"); return }
        if (base.isNotEmpty() && !base.startsWith("http://", true) && !base.startsWith("https://", true)) {
            editing = form.copy(error = "接口地址需以 http:// 或 https:// 开头"); return
        }
        val models = form.models.filter { it.id.isNotBlank() }
        if (form.source == "custom" && models.isEmpty()) { editing = form.copy(error = "至少添加一个模型"); return }
        val existing = payload?.providers.orEmpty()
        val id = if (form.source == "catalog") {
            val catalogId = form.id?.trim().orEmpty()
            if (catalogId.isEmpty()) { editing = form.copy(error = "请选择提供商"); return }
            if (form.isNew && existing.any { it.id == catalogId }) {
                editing = form.copy(error = "该提供商已添加"); return
            }
            catalogId
        } else {
            form.id ?: run {
                val baseId = name.lowercase().replace(Regex("[^a-z0-9]+"), "-").trim('-').ifEmpty { "provider" }
                var candidate = baseId
                var n = 2
                while (existing.any { it.id == candidate }) { candidate = "$baseId-${n++}" }
                candidate
            }
        }
        val body = Json.obj(
            "id" to id,
            "displayName" to name,
            "baseUrl" to base,
            "models" to models.map { it.toJson() },
            "source" to form.source,
        )
        if (form.apiKey.trim().isNotEmpty()) body.addProperty("apiKey", form.apiKey.trim())
        if (form.env.isNotEmpty()) body.add("env", Json.valueOf(form.env))
        if (form.baseUrlEnv.isNotEmpty()) body.add("baseUrlEnv", Json.valueOf(form.baseUrlEnv))
        if (!form.retryMode.isNullOrBlank()) body.addProperty("retryMode", form.retryMode)
        editing = form.copy(saving = true, error = null)
        scope.launch {
            try {
                payload = container.settingsRepository.saveProvider(body)
                refreshMeta(container)
                editing = null
                showAppToast(context, "已保存提供商")
            } catch (e: Throwable) {
                editing = editing?.copy(saving = false)
                showAppToast(context, e.message ?: "保存失败")
            }
        }
    }

    fun fetchRemoteModels(form: ProviderEditForm) {
        val base = form.baseUrl.trim()
        val catalog = form.id?.let { ProviderCatalog.byId(it) }
        if (base.isEmpty() && catalog?.fetchesRemote != true) {
            editing = form.copy(error = "请先填写接口地址"); return
        }
        editing = form.copy(fetching = true, error = null)
        scope.launch {
            try {
                val remote = container.settingsRepository.listRemoteModels(
                    base, form.apiKey.trim().ifEmpty { null }, form.id,
                )
                if (remote.isEmpty()) {
                    editing = form.copy(fetching = false)
                    showAppToast(context, "未获取到模型列表")
                } else {
                    val merged = form.models.toMutableList()
                    for (model in remote) {
                        if (merged.none { it.id == model.id }) merged.add(model)
                    }
                    editing = form.copy(fetching = false, models = merged)
                    showAppToast(context, "已获取 ${remote.size} 个模型")
                }
            } catch (e: Throwable) {
                editing = editing?.copy(fetching = false)
                showAppToast(context, e.message ?: "获取模型失败")
            }
        }
    }

    val currentEdit = editing
    if (currentEdit != null) {
        ProviderEditorPage(
            form = currentEdit,
            takenIds = payload?.providers.orEmpty().map { it.id }.toSet(),
            onChange = { editing = it },
            onBack = { editing = null },
            onForceClose = { editing = null },
            onSave = { saveProvider(it) },
            onFetchModels = { fetchRemoteModels(it) },
        )
        return
    }

    SettingsSubScaffold("模型", session, onBack) {
        if (loading || loadError != null) {
            LoadingPane(loadError) { scope.launch { load() } }
            return@SettingsSubScaffold
        }
        val data = payload
        if (data == null) {
            LoadingPane("没有模型数据") { scope.launch { load() } }
            return@SettingsSubScaffold
        }
        val routes = catalogRoutes(data)
        val workers = parseWorkers(data.workerModels)
        val selectedWorkers = workers.map { it.key }.toSet()
        val available = routes.filter { it.key !in selectedWorkers }
        val chatKey = if (!data.activeProvider.isNullOrBlank() && !data.activeModel.isNullOrBlank()) {
            "${data.activeProvider}\u0000${data.activeModel}"
        } else ""
        val chatContextK = settings.intOrNull("contextSizeK") ?: DEFAULT_CONTEXT_SIZE_K
        val workerContextK = settings.intOrNull("workerContextSizeK") ?: chatContextK
        val multiProvider = data.providers.count { it.models.isNotEmpty() } > 1
        SettingsPageScroll {
            Text("添加提供商后即可使用其模型。API 密钥可选。", color = c.secondary, style = MaterialTheme.typography.bodySmall)
            SettingsGroup {
                if (data.providers.isEmpty()) {
                    SettingsEmptyState("还没有配置提供商", "添加一个提供商并配置模型后即可开始对话。")
                }
                data.providers.forEachIndexed { index, provider ->
                    if (index > 0) XCardRowDivider(14.dp)
                    val active = provider.id == data.activeProvider
                    Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f).clickable(enabled = !busy) { openEditor(provider) }) {
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                Text(provider.displayName, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                                if (provider.source == "custom") {
                                    Text("自定义", color = c.secondary, style = MaterialTheme.typography.bodySmall)
                                }
                                if (provider.ready) {
                                    Box(Modifier.size(8.dp).clip(CircleShape).background(c.green))
                                }
                                if (active) {
                                    Text("使用中", color = c.blue, style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.Medium)
                                }
                            }
                        }
                        SettingsAction("编辑", enabled = !busy) { openEditor(provider) }
                        SettingsAction("删除", enabled = !busy, danger = true) { deleteTarget = provider }
                    }
                }
            }
            SettingsGroup {
                SettingsActionRow(
                    title = "添加模型提供商",
                    hint = "从目录或自定义接口添加后即可选用模型。",
                    action = "添加",
                    enabled = !busy,
                    onClick = { openEditor(null) },
                )
            }
            Text("模型分配", color = c.text, style = MaterialTheme.typography.titleMedium)
            Text("对话与后台 worker 使用同一份模型目录，但可以分别指定。", color = c.tertiary, style = MaterialTheme.typography.bodySmall)
            if (routes.isEmpty()) {
                Text("先在上方添加模型提供商。", color = c.tertiary, style = MaterialTheme.typography.bodySmall)
            } else {
                SettingsGroup {
                    Column(Modifier.padding(horizontal = 14.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                        Text("对话模型", color = c.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
                        Text("主智能体在对话中使用的模型。", color = c.tertiary, style = MaterialTheme.typography.bodySmall)
                    }
                    XCardRowDivider(14.dp)
                    SettingsSelectRow(
                        title = "对话模型",
                        options = routes.map { it.key to routeLabel(it, multiProvider) },
                        value = chatKey,
                        enabled = !busy,
                        onSelect = { key ->
                            val parts = key.split("\u0000")
                            if (parts.size == 2) selectModel(parts[0], parts[1])
                        },
                    )
                    val chatEfforts = data.reasoning?.efforts.orEmpty()
                    if (chatEfforts.isNotEmpty()) {
                        XCardRowDivider(14.dp)
                        SettingsSelectRow(
                            title = "思考强度",
                            options = listOf("" to "模型默认") + chatEfforts.map { it.id to it.name },
                            value = data.thinking,
                            enabled = !busy,
                            onSelect = { chooseThinking(it.ifEmpty { null }) },
                        )
                    }
                    XCardRowDivider(14.dp)
                    ContextSizeRow(
                        label = "对话上下文大小",
                        hint = "主对话使用的上限，填写 K（千 tokens），范围 8–1024。实际上限取模型窗口与此值的较小者；超过后自动压缩较早的历史。",
                        value = chatContextK,
                        saving = busy,
                        onCommit = { saveContext(Json.obj("contextSizeK" to it)) },
                    )
                }
                SettingsGroup {
                    Column(Modifier.padding(horizontal = 14.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text("Worker 模型", color = c.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
                            if (workers.isNotEmpty()) {
                                Text("已启用 ${workers.size} 个", color = c.secondary, style = MaterialTheme.typography.bodySmall)
                            }
                        }
                        Text("主智能体会在分发任务时按难度和速度从中选择。未添加时，对话模型是唯一可用的 worker 模型。", color = c.tertiary, style = MaterialTheme.typography.bodySmall)
                    }
                    XCardRowDivider(14.dp)
                    SettingsSelectRow(
                        title = "选择要启用的模型",
                        options = listOf("" to "选择要启用的模型") + available.map { it.key to routeLabel(it, multiProvider) },
                        value = addWorkerKey,
                        enabled = !busy && available.isNotEmpty(),
                        onSelect = { addWorkerKey = it },
                    )
                    XCardRowDivider(14.dp)
                    SettingsActionRow(
                        title = "添加 Worker 模型",
                        hint = if (addWorkerKey.isBlank()) "先选择要启用的模型。" else "加入后台 worker 可用目录。",
                        action = "添加",
                        enabled = !busy && addWorkerKey.isNotBlank(),
                        onClick = {
                            val parts = addWorkerKey.split("\u0000")
                            if (parts.size == 2) {
                                saveWorkerModels(workers + WorkerRoute(parts[0], parts[1]))
                                addWorkerKey = ""
                            }
                        },
                    )
                    if (workers.isEmpty()) {
                        Text(
                            "未添加，使用对话模型",
                            color = c.tertiary,
                            style = MaterialTheme.typography.bodySmall,
                            modifier = Modifier.padding(horizontal = 14.dp, vertical = 12.dp),
                        )
                    } else {
                        workers.forEach { worker ->
                            XCardRowDivider(14.dp)
                            val route = routes.firstOrNull { it.key == worker.key }
                            val name = route?.let { modelLabel(it.model) } ?: worker.model
                            val efforts = route?.let { modelEffortOptions(it.provider.id, it.model, data) }.orEmpty()
                            Row(
                                Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(name, color = c.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                                if (worker.key == chatKey) {
                                    Text("对话模型", color = c.blue, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(end = 8.dp))
                                }
                                SettingsAction("移除", enabled = !busy, danger = true) {
                                    saveWorkerModels(workers.filter { it.key != worker.key })
                                }
                            }
                            if (efforts.isNotEmpty()) {
                                SettingsSelectRow(
                                    title = "思考强度",
                                    options = listOf("" to "模型默认") + efforts,
                                    value = worker.thinking.orEmpty(),
                                    enabled = !busy,
                                    onSelect = { level ->
                                        saveWorkerModels(workers.map {
                                            if (it.key != worker.key) it
                                            else if (level.isBlank()) WorkerRoute(it.provider, it.model)
                                            else it.copy(thinking = level)
                                        })
                                    },
                                )
                            }
                        }
                    }
                    XCardRowDivider(14.dp)
                    ContextSizeRow(
                        label = "Worker 上下文大小",
                        hint = "后台 worker 任务使用的上限，填写 K（千 tokens），范围 8–1024。未单独设置时跟随对话上下文大小。",
                        value = workerContextK,
                        saving = busy,
                        onCommit = { saveContext(Json.obj("workerContextSizeK" to it)) },
                    )
                }
            }
            Text("模型提供商与 API Key 保存在节点；留空 API Key 不会覆盖已保存的密钥。",
                color = c.tertiary, style = MaterialTheme.typography.bodySmall)
        }
    }

    deleteTarget?.let { target ->
        ConfirmDialog(
            title = "删除提供商「${target.displayName}」？",
            text = "将从节点删除该提供商的配置与 API Key。如果它是当前提供商，节点会回退到其他可用配置。",
            confirmLabel = "删除", danger = true,
            onConfirm = {
                deleteTarget = null
                withBusy {
                    payload = container.settingsRepository.deleteProvider(target.id)
                    refreshMeta(container)
                    showAppToast(context, "已删除提供商")
                }
            },
            onDismiss = { deleteTarget = null },
        )
    }

}

@Composable
private fun ContextSizeRow(
    label: String,
    hint: String,
    value: Int,
    saving: Boolean,
    onCommit: (Int) -> Unit,
) {
    val c = LocalXColors.current
    var draft by remember(value) { mutableStateOf(value.toString()) }
    fun commit() {
        val parsed = draft.trim().toIntOrNull()
        if (parsed == null) {
            draft = value.toString()
            return
        }
        val next = parsed.coerceIn(CONTEXT_SIZE_K_MIN, CONTEXT_SIZE_K_MAX)
        draft = next.toString()
        if (next != value && !saving) onCommit(next)
    }
    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(label, color = c.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
        Text(hint, color = c.tertiary, style = MaterialTheme.typography.bodySmall)
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            XTextField(
                value = draft,
                onValueChange = { draft = it.filter(Char::isDigit).take(4) },
                placeholder = DEFAULT_CONTEXT_SIZE_K.toString(),
                modifier = Modifier.weight(1f),
                keyboardType = KeyboardType.Number,
                enabled = !saving,
                imeAction = ImeAction.Done,
                onImeAction = { commit() },
                onFocusChanged = { focused -> if (!focused) commit() },
            )
            Text("K", color = c.secondary, style = MaterialTheme.typography.bodyMedium)
        }
    }
}

private fun catalogRoutes(payload: ProvidersPayload): List<CatalogRoute> =
    payload.providers.flatMap { provider -> provider.models.map { CatalogRoute(provider, it) } }

private fun parseWorkers(models: JsonArray): List<WorkerRoute> =
    models.objects().mapNotNull { row ->
        val provider = row.str("provider")
        val model = row.str("model")
        if (provider.isEmpty() || model.isEmpty()) null
        else WorkerRoute(provider, model, row.strOrNull("thinking")?.takeIf { it.isNotBlank() })
    }

private fun workersJson(models: List<WorkerRoute>): JsonArray {
    val array = JsonArray()
    for (item in models) {
        val row = Json.obj("provider" to item.provider, "model" to item.model)
        if (!item.thinking.isNullOrBlank()) row.addProperty("thinking", item.thinking)
        array.add(row)
    }
    return array
}

private fun routeLabel(route: CatalogRoute, multiProvider: Boolean): String {
    val name = modelLabel(route.model)
    return if (multiProvider) "${route.provider.displayName} · $name" else name
}

private fun modelLabel(model: ProviderModel): String {
    val name = model.name.trim()
    return if (name.isNotEmpty() && name != model.id) name else formatModelName(model.id)
}

private fun formatModelName(id: String): String {
    val base = id.split("/").filter { it.isNotBlank() }.lastOrNull() ?: id
    val tokens = base.split(Regex("[-_\\s]+")).filter { it.isNotBlank() }
    if (tokens.isEmpty()) return id
    val cased = tokens.map(::caseToken)
    if (tokens.any { Regex("\\d\\.\\d").containsMatchIn(it) || Regex("^v\\d", RegexOption.IGNORE_CASE).containsMatchIn(it) }) {
        return cased.joinToString("-")
    }
    val parts = mutableListOf<String>()
    for (token in cased) {
        val previous = parts.lastOrNull()
        if (previous != null && previous.all(Char::isDigit) && token.all(Char::isDigit)) {
            parts[parts.lastIndex] = "$previous.$token"
        } else {
            parts.add(token)
        }
    }
    return parts.joinToString(" ")
}

private fun caseToken(token: String): String {
    WORD_CASES[token.lowercase()]?.let { return it }
    if (Regex("^v\\d", RegexOption.IGNORE_CASE).containsMatchIn(token)) return "V${token.drop(1)}"
    if (token.firstOrNull()?.isDigit() == true) return token
    return token.replaceFirstChar { it.uppercase() }
}

private fun modelEffortOptions(providerId: String, model: ProviderModel, payload: ProvidersPayload): List<Pair<String, String>> {
    val stored = model.reasoningEfforts
    if (stored != null && stored.isJsonPrimitive && stored.asJsonPrimitive.isBoolean && !stored.asBoolean) {
        return emptyList()
    }
    if (stored != null && stored.isJsonObject) {
        return THINKING_LEVELS.mapNotNull { id ->
            if (stored.asJsonObject.has(id)) id to (LEVEL_LABELS[id] ?: id) else null
        }
    }
    if (payload.activeProvider == providerId && payload.activeModel == model.id) {
        return payload.reasoning?.efforts.orEmpty().map { it.id to it.name }
    }
    return emptyList()
}

@Composable
private fun ProviderEditorPage(
    form: ProviderEditForm,
    takenIds: Set<String>,
    onChange: (ProviderEditForm) -> Unit,
    onBack: () -> Unit,
    onForceClose: () -> Unit,
    onSave: (ProviderEditForm) -> Unit,
    onFetchModels: (ProviderEditForm) -> Unit,
) {
    val c = LocalXColors.current
    val available = remember(takenIds) { ProviderCatalog.available(takenIds) }
    val catalogMode = form.isNew && form.source == "catalog"
    var confirmDiscard by remember { mutableStateOf(false) }
    val nameFocus = remember { FocusRequester() }
    val baseFocus = remember { FocusRequester() }
    val keyFocus = remember { FocusRequester() }
    val modelFocuses = remember { mutableListOf<Pair<FocusRequester, FocusRequester>>() }
    modelFocuses.clear()
    for (focusIndex in form.models.indices) {
        androidx.compose.runtime.key(focusIndex) {
            val idFocus = remember { FocusRequester() }
            val ctxFocus = remember { FocusRequester() }
            modelFocuses.add(idFocus to ctxFocus)
        }
    }
    val initial = remember(form.id) {
        form.copy(saving = false, fetching = false, error = null, envStatus = emptyMap(), apiKey = "")
    }
    val dirty = form.copy(saving = false, fetching = false, error = null, envStatus = emptyMap(), apiKey = "") != initial ||
        form.apiKey.isNotBlank()
    fun requestBack() {
        if (form.saving) return
        if (dirty) confirmDiscard = true else onForceClose()
    }
    BackHandler { requestBack() }

    Column(
        Modifier
            .fillMaxSize()
            .background(c.bg)
            .imePadding()
            .navigationBarsPadding()
            .dismissKeyboardOnTap(),
    ) {
        TopBar(
            title = if (form.isNew) "添加提供商" else "编辑提供商",
            subtitle = "正在配置：${form.displayName.ifBlank { form.id ?: "新提供商" }}",
            onBack = { requestBack() },
            actions = { Text("保存", color = if (form.saving) c.muted else c.blue, fontWeight = FontWeight.Medium, modifier = Modifier.clickable(enabled = !form.saving) { onSave(form) }.padding(12.dp)) },
        )
        DividerLine()
        Column(Modifier.fillMaxSize().dismissKeyboardOnTap().verticalScroll(rememberScrollState()).padding(16.dp)) {
            Text(
                "这些设置保存在节点上；提供商标识：${form.id ?: "保存后自动生成"}（${when (form.source) { "builtin" -> "内置"; "catalog" -> "目录"; else -> "自定义" }}）",
                color = c.muted, fontSize = 11.sp,
            )
            if (form.env.isNotEmpty()) {
                val configured = form.env.filter { form.envStatus[it] == true }
                Spacer(Modifier.height(4.dp))
                Text(
                    "环境变量：${form.env.joinToString(", ")}" + when {
                        form.envStatus.isEmpty() -> ""
                        configured.isNotEmpty() -> "（已检测到：${configured.joinToString(", ")}）"
                        else -> "（节点上尚未设置）"
                    },
                    color = c.muted, fontSize = 11.sp,
                )
            }
            if (form.isNew) {
                Spacer(Modifier.height(12.dp))
                AddProviderModeRow(
                    catalog = catalogMode,
                    catalogEnabled = available.isNotEmpty(),
                    onCatalog = {
                        val picked = available.firstOrNull { it.id == form.id } ?: available.firstOrNull()
                        if (picked != null) onChange(formFromCatalog(picked, form.apiKey))
                    },
                    onCustom = { onChange(emptyCustomForm(form.apiKey)) },
                )
                Spacer(Modifier.height(8.dp))
                Text(
                    if (catalogMode) "从内置目录中选择 OpenAI、Anthropic、Kimi 等提供商，填入其 API 密钥即可使用。保存后会自动使用该提供商的内置模型列表。"
                    else "连接中转站、自部署服务或其他兼容 OpenAI / Anthropic / Gemini 协议的接口，需填写 API 地址和模型。",
                    color = c.muted, fontSize = 12.sp,
                )
                if (catalogMode) {
                    if (available.isEmpty()) {
                        Spacer(Modifier.height(8.dp))
                        Text("目录中的提供商都已添加，可以改用自定义模型 API。", color = c.muted, fontSize = 12.sp)
                    } else {
                        Spacer(Modifier.height(10.dp))
                        SettingsGroup {
                            SettingsSelectRow(
                                title = "提供商",
                                options = available.map { it.id to it.displayName },
                                value = form.id.orEmpty(),
                                enabled = !form.saving,
                                onSelect = { id ->
                                    ProviderCatalog.byId(id)?.let { onChange(formFromCatalog(it, form.apiKey)) }
                                },
                            )
                        }
                    }
                }
            }
            Spacer(Modifier.height(12.dp))
            FieldLabel("名称")
            XTextField(
                value = form.displayName, onValueChange = { onChange(form.copy(displayName = it, error = null)) },
                placeholder = "DeepSeek", enabled = !form.saving, modifier = Modifier.fillMaxWidth(),
                imeAction = ImeAction.Next,
                onImeAction = { baseFocus.requestFocus() },
                focusRequester = nameFocus,
            )
            Spacer(Modifier.height(12.dp))
            FieldLabel("接口地址", if (form.source != "custom") "目录提供商可留空，使用内置地址" else null)
            XTextField(
                value = form.baseUrl, onValueChange = { onChange(form.copy(baseUrl = it, error = null)) },
                placeholder = ProviderCatalog.byId(form.id.orEmpty())?.baseUrl?.takeIf { it.isNotBlank() } ?: "https://api.example.com",
                enabled = !form.saving, modifier = Modifier.fillMaxWidth(),
                keyboardType = KeyboardType.Uri,
                imeAction = ImeAction.Next,
                onImeAction = { keyFocus.requestFocus() },
                focusRequester = baseFocus,
            )
            Spacer(Modifier.height(12.dp))
            FieldLabel("API Key", if (form.hasSavedKey) "已配置密钥，留空保持不变" else "尚未配置密钥")
            XTextField(
                value = form.apiKey, onValueChange = { onChange(form.copy(apiKey = it, error = null)) },
                placeholder = if (form.hasSavedKey) "已配置，留空不变" else "输入 API Key",
                password = true, enabled = !form.saving, modifier = Modifier.fillMaxWidth(),
                imeAction = if (form.models.isEmpty()) ImeAction.Done else ImeAction.Next,
                onImeAction = if (form.models.isEmpty()) null else {
                    { modelFocuses.getOrNull(0)?.first?.requestFocus() }
                },
                focusRequester = keyFocus,
            )
            Spacer(Modifier.height(14.dp))
            if (catalogMode) {
                Text("保存后会自动使用该提供商的内置模型列表。", color = c.muted, fontSize = 12.sp)
            } else {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("模型列表", style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium, modifier = Modifier.weight(1f))
                if (form.fetching) {
                    Text("获取中…", color = c.muted, fontSize = 12.sp)
                } else {
                    Text("获取模型", color = c.blue, fontSize = 13.sp, modifier = Modifier.clickable(enabled = !form.saving) { onFetchModels(form) }.padding(6.dp))
                }
            }
            Spacer(Modifier.height(4.dp))
            for ((index, model) in form.models.withIndex()) {
                val idFocus = modelFocuses.getOrNull(index)?.first
                val ctxFocus = modelFocuses.getOrNull(index)?.second
                val isLastModel = index == form.models.lastIndex
                Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    XTextField(
                        value = model.id,
                        onValueChange = { value ->
                            val next = form.models.toMutableList()
                            next[index] = model.copy(id = value, name = if (model.name == model.id) value else model.name)
                            onChange(form.copy(models = next, error = null))
                        },
                        placeholder = "模型 ID", enabled = !form.saving, modifier = Modifier.weight(1f),
                        imeAction = ImeAction.Next,
                        onImeAction = { ctxFocus?.requestFocus() },
                        focusRequester = idFocus,
                    )
                    Spacer(Modifier.width(6.dp))
                    XTextField(
                        value = model.contextWindow?.toString().orEmpty(),
                        onValueChange = { value ->
                            val next = form.models.toMutableList()
                            next[index] = model.copy(contextWindow = value.filter { it.isDigit() }.toIntOrNull())
                            onChange(form.copy(models = next))
                        },
                        placeholder = "上下文", enabled = !form.saving, modifier = Modifier.width(82.dp),
                        keyboardType = KeyboardType.Number,
                        imeAction = if (isLastModel) ImeAction.Done else ImeAction.Next,
                        onImeAction = if (isLastModel) null else {
                            { modelFocuses.getOrNull(index + 1)?.first?.requestFocus() }
                        },
                        focusRequester = ctxFocus,
                    )
                    Box(Modifier.size(48.dp).clickable(enabled = !form.saving) {
                        onChange(form.copy(models = form.models.toMutableList().also { it.removeAt(index) }))
                    }, contentAlignment = Alignment.Center) {
                        Icon(Icons.Outlined.Close, contentDescription = "移除模型", tint = c.tertiary, modifier = Modifier.size(18.dp))
                    }
                }
                val detected = model.detectedContextWindow
                if (detected != null) Text("上次探测窗口：$detected tokens", color = c.muted, fontSize = 11.sp)
            }
            Row(
                Modifier
                    .heightIn(min = 48.dp)
                    .clickable(enabled = !form.saving) {
                        onChange(form.copy(models = form.models + ProviderModel(id = "", name = ""), error = null))
                    }
                    .padding(horizontal = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(
                    Icons.Outlined.Add,
                    contentDescription = null,
                    tint = if (form.saving) c.caption else c.blue,
                    modifier = Modifier.size(18.dp),
                )
                Spacer(Modifier.width(4.dp))
                Text(
                    "添加模型",
                    color = if (form.saving) c.caption else c.blue,
                    style = XType.base(13f, 1.4f, FontWeight.Medium),
                )
            }
            }
            if (form.error != null) {
                Spacer(Modifier.height(4.dp))
                Text(form.error, color = c.muted, style = MaterialTheme.typography.bodySmall)
            }
            Spacer(Modifier.height(16.dp))
            XButton(
                text = if (form.saving) "保存中…" else "保存",
                onClick = { onSave(form) },
                enabled = !form.saving,
                modifier = Modifier.fillMaxWidth(),
            )
            Spacer(Modifier.height(24.dp))
        }
    }
    if (confirmDiscard) {
        ConfirmDialog(
            title = "放弃未保存的更改？",
            text = "当前提供商的修改尚未保存。",
            confirmLabel = "放弃", danger = true,
            onConfirm = { confirmDiscard = false; onForceClose() },
            onDismiss = { confirmDiscard = false },
        )
    }
}

@Composable
private fun AddProviderModeRow(
    catalog: Boolean,
    catalogEnabled: Boolean,
    onCatalog: () -> Unit,
    onCustom: () -> Unit,
) {
    val c = LocalXColors.current
    Row(
        Modifier
            .fillMaxWidth()
            .background(c.bgSoft, RoundedCornerShape(11.dp))
            .border(UiRadius.hairline, c.border, RoundedCornerShape(11.dp))
            .padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        AddProviderModeChip("第三方模型提供商", selected = catalog, enabled = catalogEnabled, onClick = onCatalog, modifier = Modifier.weight(1f))
        AddProviderModeChip("自定义模型 API", selected = !catalog, enabled = true, onClick = onCustom, modifier = Modifier.weight(1f))
    }
}

@Composable
private fun AddProviderModeChip(
    label: String,
    selected: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val c = LocalXColors.current
    Box(
        modifier
            .heightIn(min = 44.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(if (selected) c.surface else Color.Transparent)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = 9.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            color = when {
                !enabled -> c.caption
                selected -> c.text
                else -> c.secondary
            },
            fontSize = 13.sp,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}
