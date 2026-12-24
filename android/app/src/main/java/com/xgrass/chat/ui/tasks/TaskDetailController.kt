package com.xgrass.chat.ui.tasks

import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.ChatEvent
import com.xgrass.chat.data.HarnessError
import com.xgrass.chat.data.HistoryPayload
import com.google.gson.JsonObject
import com.xgrass.chat.data.PresentedFile
import com.xgrass.chat.data.QuestionAsk
import com.xgrass.chat.data.QuestionSpec
import com.xgrass.chat.data.TaskPreviewPayload
import com.xgrass.chat.data.TodoItem
import com.xgrass.chat.data.arr
import com.xgrass.chat.data.bool
import com.xgrass.chat.data.int
import com.xgrass.chat.data.obj
import com.xgrass.chat.data.objects
import com.xgrass.chat.data.str
import com.xgrass.chat.data.strOrNull
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.ChatEntry
import com.xgrass.chat.domain.ChatReducer
import com.xgrass.chat.domain.ToolUi
import com.xgrass.chat.domain.UserEntry
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest

data class TaskDetailState(
    val taskId: Int,
    val generation: Long = 0,
    val payload: TaskPreviewPayload? = null,
    val entries: List<ChatEntry> = emptyList(),
    val loading: Boolean = true,
    val error: String? = null,
    val notFound: Boolean = false,
    val forbidden: Boolean = false,
    val status: String = "",
    val pendingQuestion: QuestionAsk? = null,
    val summaryTitle: String? = null,
    val summary: String? = null,
    val summaryFiles: List<PresentedFile> = emptyList(),
    val retryText: String? = null,
    val live: Boolean = false,
) {
    val latestTodos: List<TodoItem>
        get() = entries.asSequence()
            .filterIsInstance<AssistantEntry>()
            .flatMap { it.tools.asSequence() }
            .filter { it.name == "todo_write" && it.todos.isNotEmpty() }
            .lastOrNull()?.todos ?: emptyList()
}

/** Read-only task detail loader/live reducer sharing the single ChatController SSE stream. */
class TaskDetailController(
    private val container: AppContainer,
    private val taskId: Int,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val lock = Any()
    private var state = TaskDetailState(taskId = taskId)
    private val _state = MutableStateFlow(state)
    val stateFlow: StateFlow<TaskDetailState> = _state

    private var loadingInitial = true
    private val buffered = ArrayList<ChatEvent>()
    private var jobs = ArrayList<Job>()
    private var counter = 0
    private var pendingRefetch = false
    private var started = false

    fun start() {
        if (started) return
        started = true
        val gen = container.nodeManager.currentGeneration()
        synchronized(lock) { publish(state.copy(generation = gen)) }
        jobs += scope.launch { load(silent = false, allowRefetch = true) }
        jobs += scope.launch {
            container.chatController.events.collect { (eventGen, event) ->
                if (eventGen != container.nodeManager.currentGeneration()) return@collect
                if (!matches(event)) return@collect
                synchronized(lock) {
                    if (loadingInitial) buffered.add(event) else applyLiveLocked(event)
                }
            }
        }
        jobs += scope.launch {
            var lastStatus = ""
            container.chatController.stateFlow.collectLatest { chat ->
                if (chat.streamGeneration != container.nodeManager.currentGeneration()) return@collectLatest
                if (chat.streamStatus == "open" && lastStatus == "reconnecting") {
                    calibrate()
                }
                lastStatus = if (chat.streamStatus == "reconnecting") "reconnecting" else chat.streamStatus
            }
        }
    }

    fun calibrate() {
        if (!started) return
        scope.launch { load(silent = true, allowRefetch = false) }
    }

    fun retry() {
        synchronized(lock) { publish(state.copy(loading = true, error = null, notFound = false, forbidden = false)) }
        scope.launch { load(silent = false, allowRefetch = true) }
    }

    fun close() {
        jobs.forEach { it.cancel() }
        jobs.clear()
        scope.cancel()
    }

    private fun publish(next: TaskDetailState) {
        state = next
        _state.value = next
    }

    private fun matches(event: ChatEvent): Boolean {
        return when (event.type) {
            "subagent", "subagent-settled", "subagent-summary" -> {
                val agent = event.agent ?: return false
                val id = if (agent.has("taskId")) agent.int("taskId") else agent.int("task_id")
                id == taskId
            }
            "subagent-report" -> event.taskId == taskId || event.taskReport?.taskId == taskId
            else -> false
        }
    }

    private suspend fun load(silent: Boolean, allowRefetch: Boolean) {
        val gen = container.nodeManager.currentGeneration()
        synchronized(lock) {
            loadingInitial = true
            if (!silent) publish(state.copy(loading = true, error = null, notFound = false, forbidden = false))
        }
        try {
            val payload = container.taskRepository.load(taskId)
            synchronized(lock) {
                if (gen != container.nodeManager.currentGeneration()) return
                val entries = ChatReducer.fromHistory(
                    HistoryPayload(messages = payload.messages, schedules = emptyList(), hasMore = false, beforeSeq = null),
                    gen,
                ).entries
                var status = payload.status
                var lastIndex = entries.indexOfLast { it is AssistantEntry }
                var adjusted = entries.toMutableList()
                if ((status == "running" || status == "waiting_user" || status == "retrying") && lastIndex >= 0) {
                    val a = adjusted[lastIndex] as AssistantEntry
                    adjusted[lastIndex] = a.copy(live = true, finalized = false)
                }
                if (status == "waiting_user" && payload.pendingQuestion == null) status = "waiting_user"
                publish(state.copy(
                    generation = gen,
                    payload = payload,
                    entries = adjusted,
                    loading = false,
                    error = null,
                    notFound = false,
                    forbidden = false,
                    status = status,
                    pendingQuestion = payload.pendingQuestion,
                    summary = payload.summary ?: state.summary,
                    summaryTitle = payload.summaryTitle ?: state.summaryTitle,
                    summaryFiles = if (payload.summaryFiles.isNotEmpty()) payload.summaryFiles else state.summaryFiles,
                    live = status == "running" || status == "waiting_user" || status == "retrying",
                ))
                loadingInitial = false
                val pending = buffered.toList()
                buffered.clear()
                for (event in pending) applyLiveLocked(event)
                if (pending.isNotEmpty() && allowRefetch && !pendingRefetch) {
                    pendingRefetch = true
                    scope.launch {
                        load(silent = true, allowRefetch = false)
                        pendingRefetch = false
                    }
                }
            }
        } catch (e: HarnessError) {
            if (gen != container.nodeManager.currentGeneration()) return
            synchronized(lock) {
                loadingInitial = false
                buffered.clear()
                val message = when {
                    e.status == 404 -> "任务不存在或已删除"
                    e.status == 403 -> "权限不足，无法查看该任务（403）"
                    e.status == 401 -> "节点凭据被拒绝（401），请重新鉴权"
                    e.code == "not_connected" -> "连接已断开，请返回后重新连接节点"
                    e.code == "stale_connection" -> "连接已切换，任务详情已失效"
                    else -> e.message ?: "加载任务失败"
                }
                publish(state.copy(
                    loading = false,
                    error = message,
                    notFound = e.status == 404,
                    forbidden = e.status == 403,
                    live = false,
                ))
            }
        } catch (e: Throwable) {
            synchronized(lock) {
                loadingInitial = false
                buffered.clear()
                publish(state.copy(loading = false, error = e.message ?: "加载任务失败", live = false))
            }
        }
    }

    private fun applyLiveLocked(event: ChatEvent) {
        when (event.type) {
            "subagent-summary" -> {
                val agent = event.agent ?: return
                val text = agent.strOrNull("summary")?.takeIf { it.isNotBlank() } ?: return
                publish(state.copy(
                    summaryTitle = agent.strOrNull("title") ?: state.summaryTitle,
                    summary = text,
                    summaryFiles = agent.arr("files").objects().mapNotNull { f ->
                        val path = f.str("path")
                        if (path.isBlank()) null else PresentedFile(path, f.strOrNull("description"))
                    }.ifEmpty { state.summaryFiles },
                ))
            }
            "subagent-settled" -> {
                val agent = event.agent ?: return
                val reason = agent.str("stopReason")
                val status = when (reason) {
                    "completed" -> "completed"
                    "interrupted" -> "interrupted"
                    "", "sleeping" -> "sleeping"
                    else -> "failed"
                }
                synchronized(lock) {
                    val entries = settleLive(state.entries, if (reason.isNotEmpty()) reason else "stop")
                    publish(state.copy(entries = entries, status = status, retryText = null, live = false, pendingQuestion = null))
                }
                scope.launch { load(silent = true, allowRefetch = false) }
            }
            "subagent-report" -> {
                val report = event.taskReport
                val status = when (report?.status) {
                    "failed" -> "failed"
                    "interrupted" -> "interrupted"
                    else -> "completed"
                }
                publish(state.copy(
                    status = status,
                    summary = report?.summary ?: event.summary.ifBlank { state.summary },
                    summaryTitle = report?.title ?: state.summaryTitle,
                    summaryFiles = event.files.ifEmpty { state.summaryFiles },
                    live = false,
                ))
                scope.launch { load(silent = true, allowRefetch = false) }
            }
            "subagent" -> applyAgentEvent(event)
            else -> Unit
        }
    }

    private fun applyAgentEvent(event: ChatEvent) {
        val agent = event.agent ?: return
        val kind = agent.str("event")
        if (kind.isEmpty()) return
        val turn = agent.int("turn")
        when (kind) {
            "retry" -> {
                val attempt = agent.int("attempt")
                val max = agent.int("maxAttempts", 1)
                publish(state.copy(
                    retryText = "第 $attempt/$max 次重试" + agent.strOrNull("reason")?.let { "：$it" }.orEmpty(),
                    status = "retrying",
                ))
                return
            }
            "message" -> {
                val text = agent.str("text")
                if (text.isEmpty()) return
                val settled = state.entries.map { e ->
                    if (e is AssistantEntry && e.live) e.copy(live = false, finalized = true, stopReason = "aborted") else e
                }
                val next = settled.plus(UserEntry("task-user-${counter++}", text, System.currentTimeMillis()))
                publish(state.copy(entries = next, status = "running", live = true))
                return
            }
            "turn-start" -> {
                publish(state.copy(status = state.status.takeIf { it == "waiting_user" } ?: "running", live = true))
                return
            }
            "text-delta" -> {
                val delta = agent.str("text")
                if (delta.isEmpty()) return
                val entries = updateLive { it.copy(text = it.text + delta, thinkingRunning = false, retryText = null) }
                publish(state.copy(entries = entries, status = "running", retryText = null, live = true))
                return
            }
            "reasoning-delta" -> {
                val delta = agent.str("text")
                if (delta.isEmpty()) return
                val entries = updateLive { it.copy(thinking = it.thinking + delta, thinkingRunning = true) }
                publish(state.copy(entries = entries, status = "running", live = true))
                return
            }
            "tool-start" -> {
                val name = agent.str("tool", "tool")
                val id = agent.str("toolCallId").ifEmpty { "child-tool-${counter++}" }
                val args = agent.obj("args") ?: JsonObject()
                val entries = updateLive { a ->
                    if (a.tools.any { it.id == id }) a.copy(tools = a.tools.map { if (it.id == id) it.copy(name = name, args = args, running = true) else it })
                    else a.copy(tools = a.tools + ToolUi(id, name, args = args, running = true))
                }
                publish(state.copy(entries = entries, status = "running", live = true))
                return
            }
            "tool-end" -> {
                val id = agent.str("toolCallId")
                if (id.isEmpty()) return
                val content = agent.str("content")
                val details = agent.obj("details")
                val todos = parseTodos(details)
                val files = details?.arr("files")?.objects()?.mapNotNull { f ->
                    val path = f.str("path")
                    if (path.isBlank()) null else PresentedFile(path, f.strOrNull("description"))
                } ?: emptyList()
                val entries = updateLive { a ->
                    val tools = a.tools.map {
                        if (it.id == id) it.copy(content = content.ifEmpty { it.content }, isError = agent.bool("isError"), running = false, todos = if (todos.isNotEmpty()) todos else it.todos) else it
                    }
                    a.copy(tools = tools, presented = (a.presented + files).distinctBy { it.path })
                }
                publish(state.copy(entries = entries, status = "running"))
                return
            }
            "context" -> return
            "error" -> {
                val message = agent.str("message")
                val entries = updateLive { it.copy(error = message) }
                publish(state.copy(entries = entries))
                return
            }
            "workspace-changes" -> {
                val changes = agent.obj("workspaceChanges")
                val count = changes?.arr("files")?.size() ?: 0
                if (count > 0) {
                    val entries = updateLive { it.copy(notice = "工作区变更：$count 个文件") }
                    publish(state.copy(entries = entries))
                }
                return
            }
            "turn-end" -> {
                val reason = agent.str("reason", "stop")
                val entries = state.entries.map { e ->
                    if (e is AssistantEntry && e.live) e.copy(
                        live = false, finalized = true, stopReason = reason, thinkingRunning = false,
                        durationMs = (System.currentTimeMillis() - e.timestamp).coerceAtLeast(1),
                    ) else e
                }
                publish(state.copy(entries = entries, live = false, status = state.status.takeIf { it == "waiting_user" } ?: "running"))
                return
            }
            "waiting-user" -> {
                val questions = agent.arr("questions").objects().mapIndexed { i, q ->
                    val spec = QuestionSpec.fromJson(q)
                    if (spec.id.isBlank()) spec.copy(id = "q${i + 1}") else spec
                }
                val entries = updateLive { it.copy(live = true, finalized = false) }
                publish(state.copy(
                    entries = entries,
                    status = "waiting_user",
                    pendingQuestion = QuestionAsk("live", questions),
                    live = true,
                ))
                return
            }
            "question-answered", "question-unanswered" -> {
                publish(state.copy(status = "running", pendingQuestion = null))
                return
            }
            else -> return
        }
    }

    private fun updateLive(transform: (AssistantEntry) -> AssistantEntry): List<ChatEntry> {
        val list = state.entries.toMutableList()
        val idx = list.indexOfLast { it is AssistantEntry && it.live && !it.finalized }
        if (idx >= 0) {
            list[idx] = transform(list[idx] as AssistantEntry)
            return list
        }
        val base = AssistantEntry("child-live-${counter++}", System.currentTimeMillis(), live = true, finalized = false)
        list.add(transform(base))
        return list
    }

    private fun settleLive(entries: List<ChatEntry>, stopReason: String): List<ChatEntry> =
        entries.map { e ->
            if (e is AssistantEntry && e.live) e.copy(
                live = false, finalized = true, thinkingRunning = false, stopReason = stopReason,
                durationMs = (System.currentTimeMillis() - e.timestamp).coerceAtLeast(1),
            ) else e
        }

    private fun parseTodos(details: com.google.gson.JsonObject?): List<TodoItem> =
        details?.arr("todos")?.objects()?.map { TodoItem(it.str("id"), it.str("content"), it.str("status", "pending")) }?.takeIf { it.isNotEmpty() } ?: emptyList()
}
