package com.xgrass.chat.data

import com.google.gson.JsonObject
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.ChatReducer
import com.xgrass.chat.domain.ChatState
import com.xgrass.chat.domain.ComposerCommands
import com.xgrass.chat.domain.ComposerDraftSnapshot
import com.xgrass.chat.domain.QueuedMessage
import com.xgrass.chat.domain.UserEntry
import com.xgrass.chat.domain.TtsSpeak
import com.xgrass.chat.domain.VoicePrefs
import com.xgrass.chat.ui.components.AppToast
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import java.util.Base64
import java.util.UUID

/**
 * App-scoped chat controller: one SSE stream per node session generation,
 * history buffering/merge, transport writes, approval/question/plan actions and
 * notification hooks. All writes are single-shot (no automatic retry).
 */
class ChatController(
    private val nodeManager: NodeSessionManager,
    private val store: SecureStore,
) {
    private val lock = Any()
    private var state = ChatState()
    private val _state = MutableStateFlow(state)
    val stateFlow: StateFlow<ChatState> = _state
    private val _events = MutableSharedFlow<Pair<Long, ChatEvent>>(extraBufferCapacity = 512)
    val events = _events.asSharedFlow()

    private val initialBuffer = ArrayList<ChatEvent>()
    private var buffering = false
    private var activeGeneration = 0L
    private var historyLoaded = false
    private var streamJob: Job? = null
    private var refreshJob: Job? = null
    /** Cursor currently being fetched; the same cursor allows only one request. */
    private var olderCursorInFlight: Int? = null
    /** Identifies the active older-page request so a late finally cannot clear a newer one. */
    private var olderRequestToken = 0L
    private var savedDraftRaw = ""

    /** (kind, harnessId, eventId) for local notification fan-out. */
    var onNotification: ((String, String, String) -> Unit)? = null

    /** Called after node settings change so app chrome can refresh. */
    var onNodeMetaOutdated: ((Long) -> Unit)? = null

    var voicePrefs: () -> VoicePrefs = { VoicePrefs() }
    private val autoSpokenIds = HashSet<String>()

    private fun publish(next: ChatState) {
        state = next
        _state.value = next
        persistDraftIfNeeded(next)
    }

    /** Per-node composer draft (text, mentions, quotes). */
    private fun persistDraftIfNeeded(next: ChatState) {
        val session = nodeManager.current() ?: return
        if (session.generation != activeGeneration || next.streamGeneration != activeGeneration) return
        val snapshot = ComposerDraftSnapshot(next.draft, next.draftMentions, next.draftQuotes)
        val raw = ComposerCommands.encodeDraft(snapshot)
        if (raw == savedDraftRaw) return
        savedDraftRaw = raw
        store.setPref(ComposerCommands.chatComposerDraftKey(session.harnessId), raw)
    }

    /** Called by NodeSessionManager whenever generation changes (switch/disconnect/auth loss). */
    fun handleSessionReset(generation: Long) {
        TtsPlayer.stop()
        synchronized(lock) {
            activeGeneration = generation
            autoSpokenIds.clear()
            initialBuffer.clear()
            buffering = false
            historyLoaded = false
            olderCursorInFlight = null
            olderRequestToken += 1L
            refreshJob = null
            streamJob?.cancel()
            streamJob = null
            var fresh = ChatState(streamGeneration = generation, loadingHistory = true, streamStatus = "connecting")
            val session = nodeManager.current()
            if (session != null && session.generation == generation) {
                val key = ComposerCommands.chatComposerDraftKey(session.harnessId)
                val raw = store.getPref(key)
                savedDraftRaw = raw
                val draft = ComposerCommands.decodeDraft(raw)
                fresh = fresh.copy(draft = draft.text, draftMentions = draft.mentions, draftQuotes = draft.quotes)
            } else {
                savedDraftRaw = ""
            }
            publish(fresh)
        }
        val session = nodeManager.current()
        if (session != null && session.generation == generation) {
            synchronized(lock) {
                if (generation != activeGeneration) return
                publish(ChatReducer.applyMode(state, session.meta.raw))
                buffering = true
                initialBuffer.clear()
                startStream(session)
            }
            // History is HTTP and must not wait on SSE. LAN/self-signed streams
            // can sit in idle/reconnect while /api/history would already succeed.
            session.scope.launch { loadInitialHistory(session) }
        }
    }

    private fun isActive(gen: Long): Boolean = synchronized(lock) { gen == activeGeneration } && nodeManager.isCurrent(gen)

    private fun startStream(session: NodeSession) {
        val gen = session.generation
        streamJob = session.api.subscribeEvents(
            scope = session.scope,
            onReconnected = { reloadHistory(gen) },
            onStatus = { status -> handleStatus(session, status) },
            onEvent = { event -> handleEvent(session, event) },
        )
    }

    private fun handleStatus(session: NodeSession, status: String) {
        val gen = session.generation
        if (!isActive(gen)) return
        if (status == "unauthorized" || status == "forbidden") {
            synchronized(lock) {
                if (gen != activeGeneration) return
                publish(state.copy(streamStatus = status, loadingHistory = false))
            }
            if (status == "unauthorized") nodeManager.reportAuthFailure(gen, 401, phase = RequestPhase.SSE)
            return
        }
        synchronized(lock) {
            if (gen != activeGeneration) return
            publish(state.copy(streamStatus = status))
            if (status == "open" && !historyLoaded && !buffering) {
                buffering = true
                initialBuffer.clear()
                session.scope.launch { loadInitialHistory(session) }
            }
        }
    }

    private suspend fun loadInitialHistory(session: NodeSession) {
        val gen = session.generation
        try {
            val payload = session.api.getJson("/api/history")?.let { HistoryPayload.fromJson(it) }
            if (!isActive(gen)) return
            synchronized(lock) {
                if (gen != activeGeneration) return
                if (payload != null) {
                    publish(ChatReducer.reconcileHistory(state, payload))
                } else {
                    publish(state.copy(loadingHistory = false, historyError = "历史响应为空"))
                }
                historyLoaded = true
                val buffered = initialBuffer.toList()
                initialBuffer.clear()
                buffering = false
                for (event in buffered) {
                    applyEventLocked(event)
                }
            }
            // First screen is already published; silently prefetch one older
            // page so the top buffer exists before the reader reaches it.
            val shouldPrefetch = synchronized(lock) {
                gen == activeGeneration && state.hasMore && state.beforeSeq != null && !state.loadingOlder
            }
            if (shouldPrefetch) requestOlder(session, gen, silent = true)
        } catch (e: Throwable) {
            if (!isActive(gen)) return
            if (e is HarnessError && e.isNodeAuthRejected) {
                nodeManager.reportAuthFailure(gen, e)
                return
            }
            synchronized(lock) {
                if (gen != activeGeneration) return
                publish(state.copy(loadingHistory = false, historyError = friendlyError(e)))
                historyLoaded = true
                val buffered = initialBuffer.toList()
                initialBuffer.clear()
                buffering = false
                for (event in buffered) applyEventLocked(event)
            }
        }
    }

    fun onAppForeground() {
        val session = nodeManager.current() ?: return
        val gen = session.generation
        synchronized(lock) {
            if (gen != activeGeneration) return
            if (streamJob?.isActive != true) startStream(session)
            if (!historyLoaded || buffering || refreshJob?.isActive == true) return
            refreshJob = session.scope.launch {
                reloadHistory(gen)
                val before = stateFlow.value
                val meta = runCatching { session.api.getJson("/api/meta") }.getOrNull() ?: return@launch
                synchronized(lock) {
                    if (gen == activeGeneration && state.planModeActive == before.planModeActive &&
                        state.planModePending == before.planModePending
                    ) publish(ChatReducer.applyMode(state, meta))
                }
            }
        }
    }

    private suspend fun reloadHistory(gen: Long) {
        val session = nodeManager.current() ?: return
        if (session.generation != gen) return
        val before = stateFlow.value
        if (before.loadingHistory) return
        try {
            val payload = session.api.getJson("/api/history")?.let { HistoryPayload.fromJson(it) } ?: return
            if (!isActive(gen)) return
            synchronized(lock) {
                // The foreground SSE may have already advanced past this HTTP snapshot.
                if (gen != activeGeneration || buffering || state.entries !== before.entries || state.stats != before.stats) return
                publish(ChatReducer.reconcileHistory(state, payload))
                historyLoaded = true
            }
        } catch (e: HarnessError) {
            if (e.isNodeAuthRejected) {
                if (isActive(gen)) nodeManager.reportAuthFailure(gen, e)
            }
        } catch (_: Throwable) {
            // Keep existing transcript; live-snapshot will calibrate the live row.
        }
    }

    private suspend fun handleEvent(session: NodeSession, event: ChatEvent) {
        val gen = session.generation
        if (!isActive(gen)) return
        _events.tryEmit(gen to event)
        var flushNext: QueuedMessage? = null
        var notify: Triple<String, String, String>? = null
        synchronized(lock) {
            if (gen != activeGeneration) return
            if (buffering) {
                initialBuffer.add(event)
                return
            }
            applyEventLocked(event)
            when (event.type) {
                "tts-play" -> {
                    val id = event.id.ifEmpty { event.raw.str("id") }
                    if (id.isNotEmpty() && !TtsPlayer.ownsSpeakPlayback) {
                        TtsPlayer.playClip(session.api, id, session.scope)
                    }
                }
                "done" -> {
                    val key = event.raw.strOrNull("event_id") ?: "done:${event.turn}:${event.raw.str("duration_ms")}"
                    notify = Triple("chat_done", session.harnessId, key)
                    if (state.queued.isNotEmpty() && !state.submitting) {
                        flushNext = state.queued.first()
                        publish(state.copy(queued = state.queued.drop(1), busy = false, submitting = true, submitError = null))
                    }
                }
                "schedule-trigger" -> {
                    val key = event.raw.strOrNull("event_id") ?: "schedule:${event.schedule?.id}:${event.occurrenceAt}"
                    notify = Triple("schedule_reminder", session.harnessId, key)
                }
                "approval-ask" -> {
                    val key = event.raw.strOrNull("event_id") ?: "approval:${event.requestId}"
                    notify = Triple("approval_ask", session.harnessId, key)
                }
                else -> Unit
            }
        }
        notify?.let { (kind, harnessId, eventId) -> onNotification?.invoke(kind, harnessId, eventId) }
        if (event.type == "done") maybeAutoSpeak(session)
        flushNext?.let { next ->
            session.scope.launch { sendInternal(session, next.text, next.attachments, next.mentions, false, next.plan, steer = false) }
        }
    }

    private fun applyEventLocked(event: ChatEvent) {
        publish(ChatReducer.reduce(state, event))
    }

    // ------------------------------------------------------------ UI actions

    fun updateDraft(text: String, generation: Long = stateFlow.value.streamGeneration) = updateState {
        if (generation != activeGeneration) it else it.copy(draft = text, submitError = null)
    }

    fun addAttachment(attachment: PendingAttachment, generation: Long = stateFlow.value.streamGeneration) = updateState {
        if (generation != activeGeneration) it
        else if (it.draftAttachments.size >= 8) it.copy(submitError = "最多添加 8 个附件")
        else it.copy(draftAttachments = it.draftAttachments + attachment, submitError = null)
    }

    fun removeAttachment(index: Int) = updateState {
        if (index !in it.draftAttachments.indices) it
        else it.copy(draftAttachments = it.draftAttachments.toMutableList().also { list -> list.removeAt(index) })
    }

    fun removeQueued(id: String) = updateState { s -> s.copy(queued = s.queued.filterNot { it.id == id }) }

    fun updateQueued(id: String, text: String) = updateState { s ->
        val trimmed = text.trim()
        if (trimmed.isEmpty()) s.copy(queued = s.queued.filterNot { it.id == id })
        else s.copy(queued = s.queued.map { if (it.id == id) it.copy(text = trimmed) else it })
    }

    /** Send one queued message immediately: stop the live turn, then launch it. */
    fun sendQueuedNow(id: String) {
        val session = nodeManager.current() ?: return
        val item = synchronized(lock) {
            val found = state.queued.firstOrNull { it.id == id } ?: return
            publish(state.copy(queued = state.queued.filterNot { it.id == id }))
            found
        }
        session.scope.launch {
            if (stateFlow.value.busy) runCatching { session.api.postJson("/api/abort", JsonObject()) }
            sendInternal(session, item.text, item.attachments, item.mentions, false, item.plan, steer = false)
        }
    }

    fun addMention(entry: WorkspaceEntry) = updateState { s ->
        s.copy(draftMentions = s.draftMentions.filterNot { it.path == entry.path && it.kind == entry.kind } + entry)
    }

    fun removeMention(entry: WorkspaceEntry) = updateState { s ->
        s.copy(draftMentions = s.draftMentions.filterNot { it.path == entry.path && it.kind == entry.kind })
    }

    fun addQuote(text: String) {
        val trimmed = text.trim()
        if (trimmed.isEmpty()) return
        updateState { it.copy(draftQuotes = it.draftQuotes + trimmed) }
    }

    fun removeQuote(index: Int) = updateState { s ->
        if (index !in s.draftQuotes.indices) s else s.copy(draftQuotes = s.draftQuotes.toMutableList().also { it.removeAt(index) })
    }

    suspend fun fetchWorkspaceEntries(query: String, limit: Int = 30): List<WorkspaceEntry> {
        val session = nodeManager.current() ?: return emptyList()
        val encoded = java.net.URLEncoder.encode(query, "UTF-8").replace("+", "%20")
        val payload = runCatching {
            session.api.getJson("/api/workspace-entries?q=$encoded&limit=$limit")
        }.getOrNull() ?: return emptyList()
        return payload.arr("entries").objects().mapNotNull { entry ->
            val path = entry.str("path")
            if (path.isBlank()) null else WorkspaceEntry(path, if (entry.str("kind", "file") == "dir") "dir" else "file")
        }
    }

    fun clearSubmitError() = updateState { it.copy(submitError = null) }

    fun setNotice(text: String?) {
        val trimmed = text?.trim().orEmpty()
        if (trimmed.isNotEmpty()) AppToast.info(trimmed)
        updateState { it.copy(notice = null) }
    }

    fun updateStreamStatus(status: String) = updateState { it.copy(streamStatus = status) }

    private suspend fun applyModeAwait(session: NodeSession, active: Boolean) {
        val result = runCatching { session.api.postJson("/api/mode", Json.obj("active" to active)) }.getOrNull() ?: return
        if (!isActive(session.generation)) return
        synchronized(lock) {
            if (session.generation == activeGeneration) updateState {
                if (it.streamGeneration != session.generation) it else it.copy(
                    planModeActive = result.bool("active", active),
                    planModePending = result.bool("pending", false),
                )
            }
        }
    }

    fun sendCurrentDraft(now: Boolean = false): Boolean {
        val session = nodeManager.current() ?: return false
        val busySendNow = store.getPref(KEY_BUSY_SEND, AppearanceDefaults.BUSY_SEND) == "now"
        var runCompact = false
        var afterLock: (() -> Unit)? = null
        val handled = synchronized(lock) {
            if (session.generation != activeGeneration || state.submitting) return false
            val raw = state.draft
            val compact = ComposerCommands.parseCompactCommand(raw)
            if (compact != null) {
                if (compact.usage) AppToast.info("压缩命令不接受参数")
                publish(state.copy(
                    draft = "",
                    draftMentions = emptyList(),
                    draftQuotes = emptyList(),
                    submitError = null,
                    notice = null,
                ))
                if (!compact.usage) runCompact = true
                return true
            }
            val command = ComposerCommands.parseModeCommand(raw)
            if (command != null) {
                val files = state.draftAttachments
                val mentions = state.draftMentions
                val quotes = state.draftQuotes
                val busy = state.busy
                val wasPlan = state.planModeActive
                publish(state.copy(
                    draft = "",
                    draftMentions = emptyList(),
                    draftQuotes = emptyList(),
                    draftAttachments = emptyList(),
                    submitError = null,
                ))
                val body = command.text.trim()
                if (body.isEmpty()) {
                    if (wasPlan != command.active) afterLock = { setMode(command.active) }
                    return true
                }
                val text = ComposerCommands.formatBodyWithQuotes(quotes, body)
                afterLock = {
                    session.scope.launch {
                        if (wasPlan != command.active) applyModeAwait(session, command.active)
                        sendInternal(session, text, files, mentions, now, command.active, steer = busy)
                    }
                }
                return true
            }
            val body = raw.trim()
            val files = state.draftAttachments
            val mentions = state.draftMentions
            val quotes = state.draftQuotes
            val plan = state.planModeActive
            val text = ComposerCommands.formatBodyWithQuotes(quotes, body)
            if (text.isEmpty() && files.isEmpty() && mentions.isEmpty()) return false
            if (state.busy && !busySendNow && !now) {
                val queued = QueuedMessage(UUID.randomUUID().toString(), text, files, mentions, plan)
                publish(state.copy(
                    queued = state.queued + queued,
                    draft = "",
                    draftAttachments = emptyList(),
                    draftMentions = emptyList(),
                    draftQuotes = emptyList(),
                    submitError = null,
                ))
                return true
            }
            val steer = state.busy
            val shouldNow = now || (state.busy && busySendNow)
            publish(state.copy(
                draft = "",
                draftAttachments = emptyList(),
                draftMentions = emptyList(),
                draftQuotes = emptyList(),
                submitting = true,
                submitError = null,
            ))
            afterLock = {
                session.scope.launch {
                    sendInternal(session, text, files, mentions, shouldNow, plan, steer = steer)
                }
            }
            true
        }
        if (!handled) return false
        if (runCompact) compact()
        afterLock?.invoke()
        return true
    }

    /** Voice-call utterance: send independently of the composer draft. Busy turns are steered. */
    fun sendUtterance(text: String): Boolean {
        val trimmed = text.trim()
        if (trimmed.isEmpty()) return false
        val session = nodeManager.current() ?: return false
        var afterLock: (() -> Unit)? = null
        val handled = synchronized(lock) {
            if (session.generation != activeGeneration || state.submitting) return false
            val plan = state.planModeActive
            val steer = state.busy
            publish(state.copy(submitting = true, submitError = null))
            afterLock = {
                session.scope.launch {
                    sendInternal(session, trimmed, emptyList(), emptyList(), false, plan, steer)
                }
            }
            true
        }
        if (!handled) return false
        afterLock?.invoke()
        return true
    }

    private data class SendPrepared(
        val text: String,
        val files: List<PendingAttachment>,
        val mentions: List<WorkspaceEntry>,
        val plan: Boolean,
        val steer: Boolean,
    )

    private suspend fun sendInternal(
        session: NodeSession,
        text: String,
        files: List<PendingAttachment>,
        mentions: List<WorkspaceEntry>,
        now: Boolean,
        plan: Boolean,
        steer: Boolean,
    ) {
        val gen = session.generation
        if (!isActive(gen)) return
        // Optimistic user row; the broadcast `user` event stamps its server id.
        synchronized(lock) {
            if (gen != activeGeneration) return
            val attachments = files.map { AttachmentRef(it.name, "", it.bytes.size.toLong()) }
            publish(state.copy(entries = state.entries + UserEntry("local-${UUID.randomUUID()}", text, System.currentTimeMillis(), attachments, plan = plan, serverId = null)))
        }
        try {
            val payload = Json.obj(
                "text" to text,
                "attachments" to files.map { f ->
                    Json.obj("name" to f.name, "data" to Base64.getEncoder().encodeToString(f.bytes))
                },
                "mentions" to mentions.map { Json.obj("path" to it.path, "kind" to it.kind) },
                "plan" to plan,
            )
            if (!steer) payload.addProperty("now", now)
            val result = session.api.postJson(if (steer) "/api/steer" else "/api/chat", payload)
            if (result != null && result.has("ok") && !result.bool("ok", true)) {
                throw HarnessError(result.str("error", "发送失败"), code = "send_failed")
            }
            if (!isActive(gen)) return
            synchronized(lock) {
                if (gen == activeGeneration) publish(state.copy(submitting = false))
            }
        } catch (e: HarnessError) {
            if (e.isNodeAuthRejected && isActive(gen)) {
                nodeManager.reportAuthFailure(gen, e)
            }
            restoreFailedSend(gen, text, files, e)
        } catch (e: Throwable) {
            restoreFailedSend(gen, text, files, e)
        }
    }

    fun abort() {
        AppToast.info("已请求停止")
        updateState { state ->
            state.copy(
                notice = null,
                busy = false,
                entries = state.entries.map { entry ->
                    if (entry is AssistantEntry && entry.live) {
                        entry.copy(
                            live = false,
                            finalized = true,
                            thinkingRunning = false,
                            stopReason = "aborted",
                        )
                    } else {
                        entry
                    }
                },
            )
        }
        launchSession { session ->
            session.api.postJson("/api/abort", JsonObject())
        }
    }

    fun currentApi(): HarnessApi? = nodeManager.current()?.api

    fun speakReply(text: String, key: String = "") {
        val trimmed = text.trim()
        if (trimmed.isEmpty()) return
        val session = nodeManager.current() ?: return
        val speakKey = TtsSpeak.key(key, trimmed)
        if (TtsPlayer.playback.value.activeKey == speakKey) {
            TtsPlayer.stop()
            return
        }
        TtsPlayer.speak(session.api, trimmed, session.scope, voicePrefs().ttsModel, speakKey)
    }

    private fun maybeAutoSpeak(session: NodeSession) {
        val prefs = voicePrefs()
        if (!prefs.autoTts) return
        val assistant = synchronized(lock) {
            state.entries.asReversed().filterIsInstance<AssistantEntry>().firstOrNull()
        } ?: return
        val text = assistant.text.trim()
        if (text.isEmpty() || assistant.error != null || assistant.stopReason == "aborted") return
        val first = synchronized(lock) { autoSpokenIds.add(assistant.id) }
        if (!first) return
        if (TtsPlayer.playback.value.activeKey == assistant.id) return
        TtsPlayer.speak(session.api, text, session.scope, prefs.ttsModel, assistant.id, auto = true)
    }

    fun compact() = launchSession { session ->
        val result = session.api.postJson("/api/compact", JsonObject())
        if (result != null && result.has("ok") && !result.bool("ok", true)) {
            throw HarnessError(result.str("error", "压缩失败"))
        }
    }

    fun setMode(active: Boolean) = launchSession { session ->
        val result = session.api.postJson("/api/mode", Json.obj("active" to active))
        if (result != null) {
            updateState {
                if (it.streamGeneration != session.generation) it else it.copy(
                    planModeActive = result.bool("active", active),
                    planModePending = result.bool("pending", false),
                )
            }
        }
    }

    fun answerApproval(requestId: String, allowed: Boolean, always: Boolean = false) = launchSession(removeOnSuccess = {
        updateState { s -> s.copy(approvals = s.approvals.filterNot { it.requestId == requestId }) }
    }) { session ->
        session.api.postJson("/api/approval", Json.obj("requestId" to requestId, "allowed" to allowed, "always" to always))
    }

    fun answerQuestion(requestId: String, answers: List<QuestionAnswer>) = launchSession(removeOnSuccess = {
        updateState { s -> s.copy(questions = s.questions.filterNot { it.requestId == requestId }) }
    }) { session ->
        session.api.postJson(
            "/api/question",
            Json.obj(
                "requestId" to requestId,
                "answers" to answers.map { a -> Json.obj("id" to a.id, "selected" to a.selected) },
            ),
        )
    }

    fun cancelQuestion(requestId: String) = launchSession(removeOnSuccess = {
        updateState { s -> s.copy(questions = s.questions.filterNot { it.requestId == requestId }) }
    }) { session ->
        session.api.postJson("/api/question", Json.obj("requestId" to requestId, "cancelled" to true))
    }

    fun answerPlanReview(requestId: String, approved: Boolean, feedback: String? = null) = launchSession(removeOnSuccess = {
        updateState { s -> s.copy(planReviews = s.planReviews.filterNot { it.requestId == requestId }) }
    }) { session ->
        val body = Json.obj("requestId" to requestId, "approved" to approved)
        if (!feedback.isNullOrBlank()) body.addProperty("feedback", feedback)
        session.api.postJson("/api/plan-review", body)
    }

    fun loadOlder() {
        val session = nodeManager.current() ?: return
        requestOlder(session, session.generation, silent = true)
    }

    private fun requestOlder(session: NodeSession, gen: Long, silent: Boolean) {
        val request = synchronized(lock) {
            if (gen != activeGeneration) return
            if (state.loadingOlder || olderCursorInFlight != null) return
            if (!state.hasMore || state.beforeSeq == null) return
            val cursor = state.beforeSeq!!
            olderCursorInFlight = cursor
            olderRequestToken += 1L
            val requestToken = olderRequestToken
            publish(state.copy(loadingOlder = true, historyError = null))
            cursor to requestToken
        }
        val before = request.first
        val token = request.second
        session.scope.launch {
            try {
                val payload = session.api.getJson("/api/history?beforeSeq=$before")?.let { HistoryPayload.fromJson(it) }
                if (!isActive(gen)) return@launch
                if (payload == null) {
                    synchronized(lock) {
                        if (gen == activeGeneration && olderRequestToken == token) {
                            olderCursorInFlight = null
                            publish(state.copy(loadingOlder = false, historyError = if (silent) null else "历史响应为空"))
                        }
                    }
                    return@launch
                }
                synchronized(lock) {
                    if (gen == activeGeneration && olderRequestToken == token) {
                        olderCursorInFlight = null
                        publish(ChatReducer.prependHistory(state, payload, pageBoundary = before))
                    }
                }
            } catch (e: HarnessError) {
                if (e.isNodeAuthRejected) {
                    synchronized(lock) {
                        if (gen == activeGeneration && olderRequestToken == token) {
                            olderCursorInFlight = null
                            publish(state.copy(loadingOlder = false, historyError = friendlyError(e)))
                        }
                    }
                    if (isActive(gen)) nodeManager.reportAuthFailure(gen, e)
                    return@launch
                }
                if (isActive(gen)) {
                    synchronized(lock) {
                        if (gen == activeGeneration && olderRequestToken == token) {
                            olderCursorInFlight = null
                            // Keep beforeSeq so the same cursor can be retried explicitly.
                            publish(state.copy(loadingOlder = false, historyError = if (silent) null else friendlyError(e)))
                        }
                    }
                }
            } catch (e: Throwable) {
                if (isActive(gen)) {
                    synchronized(lock) {
                        if (gen == activeGeneration && olderRequestToken == token) {
                            olderCursorInFlight = null
                            publish(state.copy(loadingOlder = false, historyError = if (silent) null else friendlyError(e)))
                        }
                    }
                }
            } finally {
                synchronized(lock) {
                    if (gen == activeGeneration && olderRequestToken == token && olderCursorInFlight == before) {
                        olderCursorInFlight = null
                        if (state.loadingOlder) publish(state.copy(loadingOlder = false))
                    }
                }
            }
        }
    }

    fun retryHistory() {
        val session = nodeManager.current() ?: return
        val gen = session.generation
        synchronized(lock) {
            publish(state.copy(loadingHistory = true, historyError = null))
            buffering = true
            initialBuffer.clear()
            historyLoaded = false
        }
        session.scope.launch { loadInitialHistory(session) }
    }

    private fun launchSession(
        removeOnSuccess: (() -> Unit)? = null,
        block: suspend (NodeSession) -> Unit,
    ) {
        val session = nodeManager.current() ?: return
        val gen = session.generation
        session.scope.launch {
            try {
                block(session)
                if (isActive(gen)) removeOnSuccess?.invoke()
            } catch (e: HarnessError) {
                if (e.isNodeAuthRejected) {
                    if (isActive(gen)) nodeManager.reportAuthFailure(gen, e)
                } else if (isActive(gen)) {
                    updateState { it.copy(submitError = friendlyError(e)) }
                }
            } catch (e: Throwable) {
                if (isActive(gen)) updateState { it.copy(submitError = friendlyError(e)) }
            }
        }
    }

    private inline fun updateState(transform: (ChatState) -> ChatState) {
        synchronized(lock) { publish(transform(state)) }
    }

    private fun restoreFailedSend(
        gen: Long,
        text: String,
        files: List<PendingAttachment>,
        error: Throwable,
    ) {
        if (!isActive(gen)) return
        synchronized(lock) {
            if (gen != activeGeneration) return
            val optimisticRemoved = state.entries.filterNot {
                it is UserEntry && it.serverId == null && it.text == text && it.id.startsWith("local-")
            }
            publish(
                state.copy(
                    entries = optimisticRemoved,
                    submitting = false,
                    submitError = friendlyError(error),
                    draft = if (state.draft.isEmpty()) text else state.draft,
                    draftAttachments = if (state.draftAttachments.isEmpty()) files else state.draftAttachments,
                ),
            )
        }
    }

    private fun friendlyError(e: Throwable): String = when (e) {
        is HarnessError -> when {
            e.status == 401 -> "节点返回 401，已暂停自动重试；保存的 Key 未删除"
            e.status == 403 -> "权限不足（403）"
            e.certificate -> "节点 TLS 证书不受信任"
            e.network -> e.message ?: "网络错误"
            else -> e.message ?: "操作失败"
        }
        is ServerError -> e.message ?: "操作失败"
        else -> e.message ?: "操作失败"
    }

    companion object {
        const val KEY_BUSY_SEND = "busy_send"
    }
}
