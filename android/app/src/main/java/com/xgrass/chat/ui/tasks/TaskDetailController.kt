package com.xgrass.chat.ui.tasks

import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.ChatEvent
import com.xgrass.chat.data.Citation
import com.xgrass.chat.data.HarnessError
import com.xgrass.chat.data.parseCitations
import com.xgrass.chat.data.HistoryPayload
import com.google.gson.JsonObject
import com.xgrass.chat.data.PresentedFile
import com.xgrass.chat.data.presentedFileFrom
import com.xgrass.chat.domain.mergePresentedFiles
import com.xgrass.chat.data.QuestionAsk
import com.xgrass.chat.data.QuestionSpec
import com.xgrass.chat.data.TaskPreviewPayload
import com.xgrass.chat.data.TaskPreviewTurnPayload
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
import com.xgrass.chat.domain.mergeDirectCitations
import com.xgrass.chat.domain.ChatReducer
import com.xgrass.chat.domain.reopenLiveAssistant
import com.xgrass.chat.domain.ComposerCommands
import com.xgrass.chat.domain.ComposerDraftSnapshot
import com.xgrass.chat.domain.ToolUi
import com.xgrass.chat.domain.UserEntry
import com.xgrass.chat.data.WorkerSummaryCard
import com.xgrass.chat.domain.isDraftTaskStatus
import com.xgrass.chat.domain.taskEventId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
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
    val summaryCitations: List<Citation> = emptyList(),
    val retryText: String? = null,
    val live: Boolean = false,
    /** Outline seqs currently loading their tool bodies. */
    val loadingProcess: Set<Int> = emptySet(),
    /** Per-seq process load failures; keep the row retryable. */
    val processErrors: Map<Int, String> = emptyMap(),
    val full: Boolean = false,
    val subAgentId: Int = 0,
    val subAgentStatus: String = "",
    val draft: String = "",
    val planModeActive: Boolean = false,
    /** The first message of a draft is on its way to the node. */
    val sendingFirstMessage: Boolean = false,
    /** This draft just started; its title and transcript may still be provisional. */
    val startingDraft: Boolean = false,
) {
    val latestFailure: String?
        get() = entries.asReversed().asSequence().filterIsInstance<AssistantEntry>()
            .firstNotNullOfOrNull { it.error?.takeIf(String::isNotBlank) }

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
    private var counter = 0
    private var loadJob: Job? = null
    private var started = false
    /** Turn bodies loaded in this task-detail version; reused by outline reloads. */
    private val turnCache = HashMap<Int, TaskPreviewTurnPayload>()
    private val turnJobs = HashMap<Int, Job>()
    private var startMetaJob: Job? = null
    private var startMetaConfirmed = false
    private var modeTouched = false

    private fun draftKey(): String {
        val nodeId = container.nodeManager.current()?.harnessId.orEmpty()
        if (nodeId.isBlank()) return ""
        return ComposerCommands.taskComposerDraftKey(nodeId, taskId.toLong())
    }

    fun updateDraft(text: String) {
        persistDraft(text)
        publish(state.copy(draft = text))
    }

    private fun persistDraft(text: String) {
        val key = draftKey()
        if (key.isBlank()) return
        container.store.setPref(key, ComposerCommands.encodeDraft(ComposerDraftSnapshot(text)))
    }

    private fun restoreDraft(): String {
        val key = draftKey()
        if (key.isBlank()) return ""
        return ComposerCommands.decodeDraft(container.store.getPref(key, "")).text
    }

    private fun isCurrent(gen: Long): Boolean = gen == container.nodeManager.currentGeneration()

    fun sendDraft(): Boolean {
        val text = state.draft.trim()
        if (text.isEmpty() || state.sendingFirstMessage) return false
        val gen = state.generation
        if (!isCurrent(gen)) return false
        val plan = state.planModeActive
        val first = state.isDraftTask
        updateDraft("")
        if (first) publish(state.copy(sendingFirstMessage = true, error = null))
        else if (state.startingDraft) publish(state.copy(entries = sealStartingUser(state.entries)))
        scope.launch {
            try {
                container.taskRepository.sendTaskMessage(taskId, text, plan = plan)
                if (first && isCurrent(gen)) {
                    synchronized(lock) {
                        publish(state.startDraft(text, System.currentTimeMillis()).copy(sendingFirstMessage = false))
                    }
                    refreshStartedDraft()
                }
            } catch (e: CancellationException) {
                if (first && isCurrent(gen)) publish(state.copy(sendingFirstMessage = false))
                throw e
            } catch (error: Exception) {
                currentCoroutineContext().ensureActive()
                if (!isCurrent(gen)) return@launch
                publish(state.copy(error = error.message ?: "发送失败", sendingFirstMessage = false))
                if (state.draft.isEmpty()) updateDraft(text)
            }
        }
        return true
    }

    /** Fetch the title, instruction and worker the node assigned to a just-started draft. */
    private fun refreshStartedDraft() {
        if (startMetaConfirmed || startMetaJob?.isActive == true) return
        val gen = state.generation
        startMetaJob = scope.launch {
            for (attempt in 0 until 4) {
                if (attempt > 0) delay(500L * attempt)
                if (!isCurrent(gen)) return@launch
                val detail = try {
                    container.taskRepository.loadDetail(taskId, "meta")
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {
                    continue
                }
                if (!isCurrent(gen)) return@launch
                synchronized(lock) { publish(state.applyStartedDraftMeta(detail)) }
                if (startedDraftConfirmed(detail.payload)) {
                    startMetaConfirmed = true
                    return@launch
                }
            }
        }
    }

    fun togglePlanMode() {
        val next = !state.planModeActive
        val gen = state.generation
        if (!isCurrent(gen)) return
        modeTouched = true
        scope.launch {
            val result = try {
                container.taskRepository.setTaskMode(taskId, next)
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                null
            }
            if (!isCurrent(gen)) return@launch
            publish(state.copy(planModeActive = result?.bool("active", next) ?: next))
        }
    }

    fun compactTask() {
        if (state.isDraftTask) return
        scope.launch { runCatching { container.taskRepository.compactTask(taskId) } }
    }

    fun interruptSubAgent() {
        val id = state.subAgentId
        if (id <= 0 || state.isDraftTask) return
        scope.launch { runCatching { container.taskRepository.interruptSubAgent(id) } }
    }

    fun start() {
        if (started) return
        started = true
        val gen = container.nodeManager.currentGeneration()
        val hint = taskHint(taskId, container.chatController.stateFlow.value, container.taskRepository.createdDraft(taskId, gen))
        publish(
            state.copy(
                generation = gen,
                payload = hint?.payload,
                subAgentId = hint?.subAgentId ?: 0,
                status = hint?.payload?.status.orEmpty(),
                loading = hint == null,
                draft = restoreDraft(),
            ),
        )
        scope.launch {
            container.chatController.events.collect { (eventGen, event) ->
                if (eventGen != gen || gen != container.nodeManager.currentGeneration()) return@collect
                if (!matches(event)) {
                    // An unmodelled task event may announce that this draft started elsewhere.
                    if (taskEventId(event) == taskId) {
                        if (state.isDraftTask) calibrate() else if (state.startingDraft) refreshStartedDraft()
                    }
                    return@collect
                }
                synchronized(lock) {
                    if (loadingInitial) buffered.add(event) else applyLiveLocked(event)
                }
            }
        }
        scope.launch {
            var lastStatus = ""
            container.chatController.stateFlow.collectLatest { chat ->
                if (chat.streamGeneration != container.nodeManager.currentGeneration()) return@collectLatest
                if (chat.streamStatus == "open" && lastStatus == "reconnecting") {
                    calibrate()
                }
                lastStatus = if (chat.streamStatus == "reconnecting") "reconnecting" else chat.streamStatus
            }
        }
        reload(silent = false)
    }

    fun calibrate() {
        if (loadJob?.isActive != true) reload(silent = true)
    }

    fun retry() {
        if (!started) return
        publish(state.copy(loading = true, full = false, error = null, notFound = false, forbidden = false))
        reload(silent = false)
    }

    private fun reload(silent: Boolean) {
        if (!started || state.generation != container.nodeManager.currentGeneration()) return
        loadJob?.cancel()
        loadJob = scope.launch { load(silent, allowRefetch = !silent) }
    }

    fun close() {
        started = false
        scope.cancel()
        turnJobs.clear()
        turnCache.clear()
        buffered.clear()
    }

    /** Explicitly expand one outline process row: fetch only its missing turn bodies. */
    fun revealProcess(entry: AssistantEntry) {
        if (!started) return
        val seqs = entry.processSeqs
        if (seqs.isEmpty()) return
        val gen = state.generation
        if (gen != container.nodeManager.currentGeneration()) return
        for (seq in seqs) {
            val cached = synchronized(lock) { turnCache[seq] }
            if (cached != null) {
                synchronized(lock) {
                    if (gen == container.nodeManager.currentGeneration()) {
                        applyTurnResultLocked(gen, entry.id, seq, cached)
                        publish(state.copy(loadingProcess = state.loadingProcess - seq, processErrors = state.processErrors - seq))
                    }
                }
                continue
            }
            val inFlight = synchronized(lock) {
                if (turnJobs[seq]?.isActive == true) {
                    true
                } else {
                    publish(
                        state.copy(
                            loadingProcess = state.loadingProcess + seq,
                            processErrors = state.processErrors - seq,
                        ),
                    )
                    false
                }
            }
            if (inFlight) continue
            val job = scope.launch {
                try {
                    val turn = container.taskRepository.loadTurn(taskId, seq)
                    synchronized(lock) {
                        if (gen != container.nodeManager.currentGeneration()) return@launch
                        turnCache[seq] = turn
                        applyTurnResultLocked(gen, entry.id, seq, turn)
                        publish(
                            state.copy(
                                loadingProcess = state.loadingProcess - seq,
                                processErrors = state.processErrors - seq,
                            ),
                        )
                    }
                } catch (e: kotlinx.coroutines.CancellationException) {
                    synchronized(lock) { publish(state.copy(loadingProcess = state.loadingProcess - seq)) }
                    throw e
                } catch (e: Throwable) {
                    synchronized(lock) {
                        if (gen == container.nodeManager.currentGeneration()) {
                            publish(
                                state.copy(
                                    loadingProcess = state.loadingProcess - seq,
                                    processErrors = state.processErrors + (seq to (e.message ?: "加载过程失败")),
                                ),
                            )
                        }
                    }
                } finally {
                    synchronized(lock) { turnJobs.remove(seq) }
                }
            }
            synchronized(lock) { turnJobs[seq] = job }
        }
    }

    fun retryProcess(entry: AssistantEntry, seq: Int) {
        synchronized(lock) { publish(state.copy(processErrors = state.processErrors - seq)) }
        revealProcess(entry.copy(processSeqs = listOf(seq), processPending = true))
    }

    private fun applyTurnResultLocked(gen: Long, entryId: String, seq: Int, turn: TaskPreviewTurnPayload) {
        var found = false
        val updated = state.entries.map { item ->
            if (item is AssistantEntry && item.processSeqs.contains(seq) && (item.id == entryId || !found)) {
                found = true
                applyTurnToEntry(item, turn, gen)
            } else item
        }
        if (found) publish(state.copy(entries = updated))
    }

    private fun applyTurnToEntry(entry: AssistantEntry, turn: TaskPreviewTurnPayload, gen: Long): AssistantEntry {
        val msg = JsonObject().apply {
            addProperty("role", "assistant")
            addProperty("seq", turn.seq)
            addProperty("thinking", turn.thinking)
            addProperty("timestamp", 0)
            val toolsArray = com.google.gson.JsonArray()
            turn.tools.forEach { toolsArray.add(it) }
            add("tools", toolsArray)
        }
        val parsed = ChatReducer.fromHistory(
            HistoryPayload(listOf(msg), emptyList(), false, null),
            gen,
            pageBoundary = Int.MAX_VALUE,
        ).entries.firstOrNull() as? AssistantEntry ?: return entry.copy(
            processSeqs = entry.processSeqs.filter { it != turn.seq },
            processPending = entry.processSeqs.any { it != turn.seq },
        )
        val remaining = entry.processSeqs.filter { it != turn.seq }
        return entry.copy(
            thinking = listOf(entry.thinking, parsed.thinking).filter { it.isNotBlank() }.joinToString("\n"),
            tools = entry.tools + parsed.tools.filter { tool -> entry.tools.none { it.id == tool.id } },
            planCards = if (parsed.planCards.isNotEmpty()) parsed.planCards else entry.planCards,
            taskCards = (entry.taskCards + parsed.taskCards).distinctBy { it.taskId },
            taskReports = entry.taskReports + parsed.taskReports,
            citations = mergeDirectCitations(entry.citations, parsed.citations),
            presented = mergePresentedFiles(entry.presented, parsed.presented),
            cards = (entry.cards + parsed.cards).distinctBy { it.id },
            processSeqs = remaining,
            processPending = remaining.isNotEmpty(),
        )
    }

    private fun applyCachedTurns(entries: List<ChatEntry>, gen: Long): List<ChatEntry> =
        entries.map { item ->
            if (item is AssistantEntry && item.processSeqs.isNotEmpty()) {
                var next: AssistantEntry = item
                for (seq in item.processSeqs) {
                    val cached = turnCache[seq] ?: continue
                    next = applyTurnToEntry(next, cached, gen)
                }
                next
            } else item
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
            if (!silent) {
                if (state.payload == null) publish(state.copy(loading = true, error = null, notFound = false, forbidden = false))
                else publish(state.copy(error = null, notFound = false, forbidden = false))
            }
        }
        // Without a card/report hint, request metadata in parallel; a late or
        // failed meta never overrides an accepted outline.
        val metaJob = if (state.payload == null) {
            CoroutineScope(kotlin.coroutines.coroutineContext).launch {
                try {
                    val detail = container.taskRepository.loadDetail(taskId, "meta")
                    val meta = detail.payload
                    if (!isActive || gen != container.nodeManager.currentGeneration() || state.full || meta.taskId != taskId) return@launch
                    publish(state.copy(
                        payload = meta,
                        generation = gen,
                        subAgentId = detail.subAgentId,
                        subAgentStatus = detail.subAgentStatus,
                        status = meta.status.ifBlank { state.status },
                    ))
                } catch (e: kotlinx.coroutines.CancellationException) {
                    throw e
                } catch (_: Exception) {
                    // The outline request reports failure.
                }
            }
        } else null
        try {
            val detail = container.taskRepository.loadDetail(taskId, "outline")
            val payload = detail.payload
            metaJob?.cancel()
            kotlin.coroutines.coroutineContext.ensureActive()
            synchronized(lock) {
                if (gen != container.nodeManager.currentGeneration()) return
                val entries = buildEntries(payload, gen)
                val status = payload.status
                val wasStarting = state.startingDraft || state.isDraftTask
                val loaded = state.reconcileLoaded(
                    state.copy(
                        generation = gen,
                        payload = payload,
                        full = true,
                        subAgentId = detail.subAgentId,
                        subAgentStatus = detail.subAgentStatus,
                        retryText = state.retryText.takeIf { status == "retrying" },
                        entries = entries,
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
                    ),
                )
                // A mode toggle made while this load was in flight wins over the snapshot.
                publish(if (modeTouched && isDraftTaskStatus(status)) loaded.copy(planModeActive = state.planModeActive) else loaded)
                loadingInitial = false
                val pending = buffered.toList()
                buffered.clear()
                for (event in pending) {
                    val agent = event.agent
                    if (wasStarting && event.type == "subagent" && agent != null && isReplayedFirstMessage(state.entries, agent)) continue
                    applyLiveLocked(event)
                }
                if (pending.isNotEmpty() && allowRefetch && pending.none { it.type == "subagent-settled" || it.type == "subagent-report" }) {
                    reload(silent = true)
                }
            }
            for (entry in state.entries) {
                if (entry is AssistantEntry && entry.live && entry.processPending) {
                    revealProcess(entry)
                }
            }
        } catch (e: HarnessError) {
            metaJob?.cancel()
            kotlin.coroutines.coroutineContext.ensureActive()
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
                publish(
                    state.copy(
                        loading = false,
                        error = message,
                        notFound = e.status == 404,
                        forbidden = e.status == 403,
                        live = false,
                    ),
                )
            }
        } catch (e: kotlinx.coroutines.CancellationException) {
            metaJob?.cancel()
            throw e
        } catch (e: Throwable) {
            metaJob?.cancel()
            kotlin.coroutines.coroutineContext.ensureActive()
            if (gen != container.nodeManager.currentGeneration()) return
            synchronized(lock) {
                loadingInitial = false
                buffered.clear()
                publish(state.copy(loading = false, error = e.message ?: "加载任务失败", live = false))
            }
        }
    }

    private fun buildEntries(payload: TaskPreviewPayload, gen: Long): List<ChatEntry> {
        val entries = ChatReducer.fromHistory(
            HistoryPayload(messages = payload.messages, schedules = emptyList(), hasMore = false, beforeSeq = null),
            gen,
        ).entries
        val status = payload.status
        val lastIndex = entries.indexOfLast { it is AssistantEntry }
        val adjusted = entries.toMutableList()
        if ((status == "running" || status == "waiting_user" || status == "retrying") && lastIndex >= 0) {
            val a = adjusted[lastIndex] as AssistantEntry
            adjusted[lastIndex] = reopenLiveAssistant(a)
        }
        val fallback = if (payload.summary.isNullOrBlank() && payload.summaryFiles.isEmpty()) {
            payload.copy(
                summary = state.summary,
                summaryTitle = state.summaryTitle,
                summaryFiles = state.summaryFiles,
                summaryCitations = state.summaryCitations,
            )
        } else if (payload.summaryCitations.isEmpty()) {
            payload.copy(summaryCitations = state.summaryCitations)
        } else payload
        return attachTrailingSummary(applyCachedTurns(adjusted, gen), fallback)
    }

    private fun applyLiveLocked(event: ChatEvent) {
        when (event.type) {
            "subagent-summary" -> {
                val agent = event.agent ?: return
                val text = agent.strOrNull("summary")?.takeIf { it.isNotBlank() } ?: return
                val files = agent.arr("files").objects().mapNotNull { f -> presentedFileFrom(f) }
                val title = agent.strOrNull("title")
                val snapshot = parseCitations(agent.arr("citations"))
                val fallback = state.entries.lastOrNull { it is AssistantEntry }?.let { (it as AssistantEntry).citations } ?: emptyList()
                val citations = if (snapshot.isNotEmpty()) snapshot else fallback
                publish(state.copy(
                    entries = applyWorkerSummary(
                        state.entries,
                        WorkerSummaryCard(title, text, files, citations = citations),
                    ),
                    summaryTitle = title,
                    summary = text,
                    summaryFiles = files,
                    summaryCitations = citations,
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
                reload(silent = true)
            }
            "subagent-report" -> {
                val report = event.taskReport
                val status = when (report?.status) {
                    "failed" -> "failed"
                    "interrupted" -> "interrupted"
                    else -> "completed"
                }
                val text = report?.summary?.takeIf { it.isNotBlank() } ?: event.summary.ifBlank { state.summary }
                val title = report?.title ?: state.summaryTitle
                val files = event.files.ifEmpty { state.summaryFiles }
                val reportCitations = report?.citations ?: emptyList()
                val fallback = state.entries.lastOrNull { it is AssistantEntry }?.let { (it as AssistantEntry).citations } ?: emptyList()
                val citations = if (reportCitations.isNotEmpty()) reportCitations else fallback
                val settled = settleLive(state.entries, status)
                val entries = if (text.isNullOrBlank() && files.isEmpty()) settled
                    else applyWorkerSummary(
                        settled,
                        WorkerSummaryCard(title, text.orEmpty(), files, citations = citations),
                    )
                publish(state.copy(
                    status = status,
                    summary = text,
                    summaryTitle = title,
                    summaryFiles = files,
                    summaryCitations = citations,
                    entries = entries,
                    pendingQuestion = null,
                    retryText = null,
                    live = false,
                ))
                reload(silent = true)
            }
            "subagent" -> applyAgentEvent(event)
            else -> Unit
        }
    }

    private fun applyAgentEvent(event: ChatEvent) {
        val agent = event.agent ?: return
        val kind = agent.str("event")
        if (state.isDraftTask || state.startingDraft) {
            val wasDraft = state.isDraftTask
            val prepared = state.beforeAgentEvent(agent, System.currentTimeMillis()) ?: return
            if (prepared != state) publish(prepared)
            if (wasDraft && !state.isDraftTask) refreshStartedDraft()
            else if (state.startingDraft && (kind == "message" || kind == "turn-start")) refreshStartedDraft()
            if (wasDraft && kind == "mode") return
        }
        if (kind.isEmpty()) return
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
                val echoed = replaceStartingUser(state.entries, text)
                if (echoed != null) {
                    publish(state.copy(entries = echoed, status = "running", live = true))
                    return
                }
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
                val toolCitations = details?.let { parseCitations(it.arr("citations")) } ?: emptyList()
                val files = details?.arr("files")?.objects()?.mapNotNull { f -> presentedFileFrom(f) } ?: emptyList()
                val entries = updateLive { a ->
                    val tools = a.tools.map {
                        if (it.id == id) it.copy(
                            content = content.ifEmpty { it.content },
                            isError = agent.bool("isError") || agent.bool("is_error"),
                            running = false,
                            todos = if (todos.isNotEmpty()) todos else it.todos,
                            citations = if (toolCitations.isNotEmpty()) toolCitations else it.citations,
                        ) else it
                    }
                    a.copy(
                        tools = tools,
                        presented = mergePresentedFiles(a.presented, files),
                        citations = mergeDirectCitations(a.citations, toolCitations),
                    )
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
                    pendingQuestion = QuestionAsk(agent.str("requestId").ifBlank { "live" }, questions),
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
