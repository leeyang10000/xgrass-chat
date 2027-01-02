package com.xgrass.chat.domain

import com.google.gson.JsonObject
import com.xgrass.chat.data.AppMessageView
import com.xgrass.chat.data.AssistantMetrics
import com.xgrass.chat.data.AttachmentRef
import com.xgrass.chat.data.ApprovalAsk
import com.xgrass.chat.data.ChatEvent
import com.xgrass.chat.data.Citation
import com.xgrass.chat.data.HistoryPayload
import com.xgrass.chat.data.parseCitations
import com.xgrass.chat.data.Json
import com.xgrass.chat.data.PlanCard
import com.xgrass.chat.data.PlanReviewAsk
import com.xgrass.chat.data.PresentedFile
import com.xgrass.chat.data.QuestionAsk
import com.xgrass.chat.data.QuestionSpec
import com.xgrass.chat.data.ReminderRef
import com.xgrass.chat.data.ScheduleRecord
import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.data.TaskReportCard
import com.xgrass.chat.data.TodoItem
import com.xgrass.chat.data.WorkerSummaryCard
import com.xgrass.chat.data.WorkspaceChangedFileView
import com.xgrass.chat.data.WorkspaceChangesView
import com.xgrass.chat.data.arr
import com.xgrass.chat.data.bool
import com.xgrass.chat.data.int
import com.xgrass.chat.data.intOrNull
import com.xgrass.chat.data.long
import com.xgrass.chat.data.obj
import com.xgrass.chat.data.objects
import com.xgrass.chat.data.str
import com.xgrass.chat.data.strOrNull
import com.xgrass.chat.data.presentedFileFrom

internal fun presentedPathKey(path: String): String {
    var value = path.trim().replace('\\', '/')
    if (value.startsWith("//?/") || value.startsWith("//./")) value = value.substring(4)
    if (value.length >= 2 && value[1] == ':' && value[0].isLetter()) {
        value = value[0].uppercaseChar() + value.substring(1)
    }
    val drive = value.length >= 2 && value[1] == ':' && value[0].isLetter()
    val unc = value.startsWith("//")
    val absolute = value.startsWith("/")
    val parts = ArrayList<String>()
    for (part in value.split('/')) {
        if (part.isEmpty() || part == ".") continue
        if (part == ".." && parts.isNotEmpty() && parts.last() != "..") {
            parts.removeAt(parts.size - 1)
            continue
        }
        parts.add(part)
    }
    val joined = parts.joinToString("/")
    return when {
        unc -> "//" + joined.trimStart('/')
        !drive && absolute -> "/$joined"
        else -> joined
    }
}

private fun looksWindowsPath(key: String): Boolean =
    key.length >= 2 && key[1] == ':' && key[0].isLetter()

private fun presentedBasename(path: String): String = path.substringAfterLast('/').substringAfterLast('\\')

internal fun presentedPathsMatch(a: String, b: String): Boolean {
    val left = presentedPathKey(a)
    val right = presentedPathKey(b)
    if (left.isEmpty() || right.isEmpty()) return false
    if (left == right) return true
    val windows = looksWindowsPath(left) || looksWindowsPath(right)
    if (windows && left.equals(right, ignoreCase = true)) return true
    val longer = if (left.length >= right.length) left else right
    val shorter = if (left.length >= right.length) right else left
    val suffix = if (shorter.startsWith("/")) shorter else "/$shorter"
    return if (windows) longer.endsWith(suffix, ignoreCase = true) else longer.endsWith(suffix)
}

private fun isAbsolutePresentedPath(path: String): Boolean {
    val key = presentedPathKey(path)
    return key.startsWith("/") || looksWindowsPath(key)
}

private fun preferPresentedPath(current: String, incoming: String): String {
    val currentAbs = isAbsolutePresentedPath(current)
    val incomingAbs = isAbsolutePresentedPath(incoming)
    if (currentAbs != incomingAbs) return if (currentAbs) current else incoming
    return if (presentedPathKey(incoming).length > presentedPathKey(current).length) incoming else current
}

private fun samePresentedFileReference(a: PresentedFile, b: PresentedFile): Boolean {
    if (a.taskId != null && b.taskId != null && a.taskId != b.taskId) return false
    if (presentedPathsMatch(a.path, b.path)) return true
    val leftTask = a.taskId
    val rightTask = b.taskId
    if (leftTask == null || rightTask == null || leftTask <= 0 || leftTask != rightTask) return false
    val left = presentedBasename(a.path)
    val right = presentedBasename(b.path)
    if (left.isEmpty() || right.isEmpty()) return false
    val windows = looksWindowsPath(presentedPathKey(a.path)) || looksWindowsPath(presentedPathKey(b.path))
    return if (windows) left.equals(right, ignoreCase = true) else left == right
}

internal fun mergePresentedFiles(current: List<PresentedFile>, incoming: List<PresentedFile>): List<PresentedFile> {
    if (incoming.isEmpty() && current.size <= 1) return current
    val next = ArrayList<PresentedFile>()
    for (file in current + incoming) {
        val index = next.indexOfFirst { samePresentedFileReference(it, file) }
        if (index < 0) {
            next.add(file)
            continue
        }
        val existing = next[index]
        val path = preferPresentedPath(existing.path, file.path)
        val description = file.description ?: existing.description
        val taskId = file.taskId ?: existing.taskId
        if (existing.path == path && existing.description == description && existing.taskId == taskId) continue
        next[index] = PresentedFile(path, description, taskId)
    }
    return next
}

internal fun stampPresentedTaskId(files: List<PresentedFile>, taskId: Int?): List<PresentedFile> {
    if (taskId == null || taskId <= 0 || files.isEmpty()) return files
    return files.map { if (it.taskId == null) it.copy(taskId = taskId) else it }
}

sealed interface ChatEntry {
    val id: String
}

data class UserEntry(
    override val id: String,
    val text: String,
    val timestamp: Long,
    val attachments: List<AttachmentRef> = emptyList(),
    val reminder: ReminderRef? = null,
    val plan: Boolean = false,
    val serverId: String? = null,
) : ChatEntry

data class ToolUi(
    val id: String,
    val name: String,
    val title: String? = null,
    val args: JsonObject = JsonObject(),
    val content: String = "",
    val isError: Boolean = false,
    val running: Boolean = false,
    val todos: List<TodoItem> = emptyList(),
    val citations: List<Citation> = emptyList(),
)

data class AssistantEntry(
    override val id: String,
    val timestamp: Long,
    val thinking: String = "",
    val thinkingRunning: Boolean = false,
    val text: String = "",
    /** Consecutive history replies before merge; used when folded replies = final. */
    val replyParts: List<String> = emptyList(),
    val tools: List<ToolUi> = emptyList(),
    val planCards: List<PlanCard> = emptyList(),
    val taskCards: List<TaskCard> = emptyList(),
    val taskReports: List<TaskReportCard> = emptyList(),
    val presented: List<PresentedFile> = emptyList(),
    val cards: List<ScheduleRecord> = emptyList(),
    val error: String? = null,
    val stopReason: String = "stop",
    val durationMs: Long = 0,
    val live: Boolean = false,
    val finalized: Boolean = false,
    val retryText: String? = null,
    val notice: String? = null,
    val metrics: AssistantMetrics? = null,
    /** Outline task preview rows without tool bodies: seqs to load on expand. */
    val processSeqs: List<Int> = emptyList(),
    val processPending: Boolean = false,
    val processCounts: ProcessCountBuckets = ProcessCountBuckets(),
    val processSummary: String = "",
    val workerSummary: WorkerSummaryCard? = null,
    val workspaceChanges: List<WorkspaceChangesView> = emptyList(),
    val appMessages: List<AppMessageView> = emptyList(),
    /** Direct tool citations for this answer (legacy/plain answers only). */
    val citations: List<Citation> = emptyList(),
) : ChatEntry {
    /** Outline counts, pending seqs, or already-loaded steps — one process bar. */
    val hasProcessBar: Boolean
        get() = thinking.isNotBlank() || tools.isNotEmpty() || processPending ||
            processSeqs.isNotEmpty() || !processCounts.isEmpty
}

/** Outline `process` buckets. Consecutive assistant rows add these together. */
data class ProcessCountBuckets(
    val thoughts: Int = 0,
    val reads: Int = 0,
    val edits: Int = 0,
    val commands: Int = 0,
    val tools: Int = 0,
) {
    val isEmpty: Boolean
        get() = thoughts == 0 && reads == 0 && edits == 0 && commands == 0 && tools == 0

    fun adding(other: ProcessCountBuckets) = ProcessCountBuckets(
        thoughts + other.thoughts,
        reads + other.reads,
        edits + other.edits,
        commands + other.commands,
        tools + other.tools,
    )

    fun formatted(locale: String = "zh"): String {
        val en = locale == "en"
        fun part(n: Int, zh: String, singular: String): String {
            val word = if (en) if (n == 1) singular else "${singular}s" else zh
            return "$n $word"
        }
        val parts = ArrayList<String>()
        if (commands > 0) parts.add(part(commands, "条命令", "command"))
        if (edits > 0) parts.add(part(edits, "次修改", "edit"))
        if (thoughts > 0) parts.add(part(thoughts, "次思考", "thought"))
        if (reads > 0) parts.add(part(reads, "次读取", "read"))
        if (tools > 0) parts.add(part(tools, "个工具", "tool"))
        return if (parts.isEmpty()) "" else parts.joinToString(if (en) ", " else "，", prefix = "+ ")
    }

    companion object {
        fun from(process: JsonObject?): ProcessCountBuckets {
            if (process == null) return ProcessCountBuckets()
            return ProcessCountBuckets(
                thoughts = process.int("thoughts"),
                reads = process.int("reads"),
                edits = process.int("edits"),
                commands = process.int("commands"),
                tools = process.int("tools"),
            )
        }
    }
}

private fun AssistantEntry.hasVisibleContent(): Boolean =
    error != null || text.isNotBlank() || thinking.isNotEmpty() || tools.isNotEmpty() ||
        taskCards.isNotEmpty() || taskReports.isNotEmpty() || workerSummary != null ||
        planCards.isNotEmpty() || presented.isNotEmpty() || cards.isNotEmpty() ||
        appMessages.isNotEmpty() || workspaceChanges.isNotEmpty() || processPending ||
        processSeqs.isNotEmpty() || !processCounts.isEmpty

data class CompactEntry(
    override val id: String,
    val timestamp: Long,
    val count: Int = 0,
    val summary: String = "",
    val live: Boolean = false,
) : ChatEntry

data class ReminderEntry(
    override val id: String,
    val schedule: ScheduleRecord,
    val occurrenceAt: Long?,
    val prompt: String,
) : ChatEntry

data class JobEntry(
    override val id: String,
    val label: String,
    val status: String,
    val output: String?,
    val timestamp: Long,
) : ChatEntry

data class QueuedMessage(
    val id: String,
    val text: String,
    val attachments: List<com.xgrass.chat.data.PendingAttachment> = emptyList(),
    val mentions: List<com.xgrass.chat.data.WorkspaceEntry> = emptyList(),
    val plan: Boolean = false,
)

data class ChatState(
    val entries: List<ChatEntry> = emptyList(),
    val schedules: List<ScheduleRecord> = emptyList(),
    val busy: Boolean = false,
    val queued: List<QueuedMessage> = emptyList(),
    val streamStatus: String = "idle",
    val streamGeneration: Long = 0,
    val approvals: List<ApprovalAsk> = emptyList(),
    val questions: List<QuestionAsk> = emptyList(),
    val planReviews: List<PlanReviewAsk> = emptyList(),
    val todos: List<TodoItem> = emptyList(),
    val planModeActive: Boolean = false,
    val planModePending: Boolean = false,
    val stats: SessionStats = SessionStats(),
    val hasMore: Boolean = false,
    val beforeSeq: Int? = null,
    val loadingHistory: Boolean = false,
    val loadingOlder: Boolean = false,
    val historyError: String? = null,
    val draft: String = "",
    val draftAttachments: List<com.xgrass.chat.data.PendingAttachment> = emptyList(),
    val draftMentions: List<com.xgrass.chat.data.WorkspaceEntry> = emptyList(),
    val draftQuotes: List<String> = emptyList(),
    val submitting: Boolean = false,
    val submitError: String? = null,
    val notice: String? = null,
) {
    val contextPercent: Int? get() = stats.contextPercent

    /** Session exists but history/stream has not arrived — show a loading pane, not the empty composer. */
    val awaitingSessionData: Boolean
        get() = entries.isEmpty() &&
            historyError == null &&
            (loadingHistory || streamStatus == "connecting" || streamStatus == "reconnecting")

    val recentTasks: List<TaskCard>
        get() {
            val tasks = mutableMapOf<Int, TaskCard>()
            for (entry in entries) {
                if (entry !is AssistantEntry) continue
                for (card in entry.taskCards) if (card.taskId > 0) tasks[card.taskId] = card
                for (report in entry.taskReports) {
                    if (report.taskId <= 0) continue
                    val card = tasks[report.taskId] ?: TaskCard(report.taskId)
                    tasks[report.taskId] = card.copy(
                        task = card.task.ifEmpty { report.task.ifEmpty { report.title.orEmpty() } },
                        title = card.title.ifEmpty { report.shortTitle.orEmpty() },
                        subAgentName = card.subAgentName.ifEmpty { report.subAgentName },
                        status = report.status,
                    )
                }
            }
            return tasks.values.sortedByDescending { it.taskId }
        }

    /** Cards still considered active for the collapsible task list (history cards stay in timeline). */
    val runningTasks: List<TaskCard>
        get() = entries.asSequence()
            .filterIsInstance<AssistantEntry>()
            .flatMap { it.taskCards.asSequence() }
            .filter { it.status == "pending" || it.status == "running" || it.status == "waiting_user" || it.status == "sleeping" }
            .distinctBy { it.taskId }
            .toList()

    val allTasks: List<TaskCard>
        get() = entries.asSequence()
            .filterIsInstance<AssistantEntry>()
            .flatMap { it.taskCards.asSequence() }
            .distinctBy { it.taskId }
            .toList()
}

object ChatReducer {
    fun fromHistory(
        payload: HistoryPayload,
        generation: Long,
        keepLive: AssistantEntry? = null,
        pageBoundary: Int? = null,
    ): ChatState {
        val entries = ArrayList<ChatEntry>()
        var ordinal = 0
        var roundStart: Long? = null
        val usedIds = HashSet<String>()
        val boundary = pageBoundary ?: payload.beforeSeq ?: Int.MAX_VALUE
        // Stable across pages: prefer the server message id or seq; otherwise a
        // page-boundary + role + page-ordinal combination. Duplicate pages never
        // produce duplicate entry ids.
        fun stableId(item: JsonObject, role: String): String {
            val explicit = item.strOrNull("id")?.takeIf { it.isNotBlank() }?.let { "id-$it" }
                ?: item.intOrNull("seq")?.let { "seq-$it" }
            val base = if (explicit != null) "h-$explicit-$role"
            else "h-p${boundary.coerceAtLeast(0)}-$role-${ordinal}"
            ordinal += 1
            var candidate = base
            var suffix = 2
            while (!usedIds.add(candidate)) {
                candidate = "$base-$suffix"
                suffix += 1
            }
            return candidate
        }
        for (item in payload.messages) {
            val role = item.str("role")
            when (role) {
                "compact" -> entries.add(
                    CompactEntry(
                        id = stableId(item, "compact"),
                        timestamp = item.long("timestamp"),
                        count = item.int("count"),
                        summary = item.str("summary"),
                    ),
                )
                "job" -> {
                    val ts = item.long("timestamp")
                    entries.add(
                        AssistantEntry(
                            id = stableId(item, "job"),
                            timestamp = roundStart ?: ts,
                            tools = listOf(
                                ToolUi(
                                    id = "job-${item.str("jobId")}",
                                    name = "job",
                                    title = item.str("label").ifEmpty { "后台任务" },
                                    content = item.str("output"),
                                ),
                            ),
                            finalized = true,
                            metrics = AssistantMetrics(),
                        ),
                    )
                }
                "user" -> {
                    val ts = item.long("timestamp")
                    roundStart = ts
                    val reminderObj = item.obj("reminder")
                    if (reminderObj != null) {
                        val scheduleId = reminderObj.strOrNull("scheduleId")
                        val title = reminderObj.strOrNull("title")
                        val prompt = reminderObj.strOrNull("prompt")
                        val schedule = payload.schedules.firstOrNull { s ->
                            (scheduleId != null && s.id == scheduleId) || (title != null && s.title == title)
                        } ?: ScheduleRecord(
                            id = scheduleId ?: "reminder-${ordinal}",
                            title = title ?: "自动提醒",
                            prompt = prompt.orEmpty(),
                            target = "this_session",
                            frequency = "已触发",
                            createdAt = ts,
                            updatedAt = ts,
                        )
                        entries.add(
                            ReminderEntry(
                                id = stableId(item, "reminder"),
                                schedule = schedule.copy(prompt = prompt?.takeIf { it.isNotEmpty() } ?: schedule.prompt),
                                occurrenceAt = reminderObj.get("occurrenceAt")?.let { runCatching { it.asLong }.getOrNull() } ?: ts,
                                prompt = prompt.orEmpty(),
                            ),
                        )
                    } else {
                        entries.add(
                            UserEntry(
                                id = stableId(item, "user"),
                                text = item.str("text"),
                                timestamp = ts,
                                attachments = parseAttachments(item),
                                plan = item.bool("plan"),
                            ),
                        )
                    }
                }
                "assistant" -> {
                    val ts = item.long("timestamp")
                    val report = item.obj("taskReport")?.let { TaskReportCard.fromJson(it) }
                    val tools = item.arr("tools").objects().mapNotNull { t ->
                        // Worker `present` rebuilds file cards; it is not a process row on a report.
                        if (report != null && t.str("name") == "present") return@mapNotNull null
                        val details = t.obj("details")
                        ToolUi(
                            id = t.str("id").ifEmpty { "${item.intOrNull("seq") ?: ordinal}-tool" },
                            name = t.str("name"),
                            args = t.obj("args") ?: JsonObject(),
                            content = t.str("content"),
                            isError = t.bool("isError"),
                            running = false,
                            todos = parseTodos(details),
                            citations = details?.let { parseCitations(it.arr("citations")) } ?: emptyList(),
                        )
                    }
                    val directCitations = ArrayList<Citation>()
                    for (c in parseCitations(item.arr("citations"))) directCitations.add(c)
                    for (t in item.arr("tools").objects()) {
                        val details = t.obj("details") ?: continue
                        for (c in parseCitations(details.arr("citations"))) directCitations.add(c)
                    }
                    val planCards = ArrayList<PlanCard>()
                    val taskCards = ArrayList<TaskCard>()
                    val presented = ArrayList<PresentedFile>()
                    val schedules = ArrayList<ScheduleRecord>()
                    for (t in item.arr("tools").objects()) {
                        val details = t.obj("details") ?: continue
                        val plan = details.strOrNull("plan")
                        if (!plan.isNullOrEmpty() || t.str("name") == "exit_plan_mode") {
                            planCards.add(
                                PlanCard(
                                    id = "plan-${t.str("id")}",
                                    title = details.str("title", "计划"),
                                    path = details.strOrNull("path"),
                                    plan = plan,
                                ),
                            )
                        }
                        val single = details.obj("taskCard")
                        if (single != null) taskCards.add(TaskCard.fromJson(single))
                        details.arr("taskCards").objects().forEach { taskCards.add(TaskCard.fromJson(it)) }
                        details.arr("files").objects().forEach {
                            presentedFileFrom(it)?.let { file -> presented.add(file) }
                        }
                        details.obj("schedule")?.let { schedules.add(ScheduleRecord.fromJson(it)) }
                    }
                    for (itemFile in item.arr("presented").objects()) {
                        presentedFileFrom(itemFile)?.let { file -> presented.add(file) }
                    }
                    var mergedPresented = mergePresentedFiles(emptyList(), stampPresentedTaskId(presented, report?.taskId))
                    val usageRaw = item.obj("usage")
                    val metrics = TurnMetrics.fromHistory(usageRaw) ?: AssistantMetrics()
                    val usageDuration = TurnMetrics.historyDurationMs(usageRaw)
                    val process = item.obj("process")
                    val seq = item.intOrNull("seq")
                    val processPending = process?.bool("pending") == true && seq != null
                    val processSeqs = if (processPending) listOf(seq!!) else emptyList()
                    val processCounts = ProcessCountBuckets.from(process)
                    val processSummary = processCounts.formatted()
                    val workerSummary = item.obj("workerSummary")?.let { ws ->
                        WorkerSummaryCard(
                            title = ws.strOrNull("title"),
                            summary = ws.str("summary"),
                            files = ws.arr("files").objects().mapNotNull { f -> presentedFileFrom(f) },
                            citations = parseCitations(ws.arr("citations")),
                        )
                    }
                    mergedPresented = mergePresentedFiles(
                        mergedPresented,
                        stampPresentedTaskId(workerSummary?.files.orEmpty(), report?.taskId),
                    )
                    val workspaceChanges = parseWorkspaceChanges(item.obj("workspaceChanges"))
                    val appMessages = item.arr("appMessages").objects().map { m ->
                        AppMessageView(
                            id = m.str("id").ifEmpty { "app-msg-${m.long("timestamp")}" },
                            appKey = m.str("appKey"),
                            appId = m.str("appId"),
                            appName = m.str("appName"),
                            appIcon = m.strOrNull("appIcon"),
                            appChannel = m.str("appChannel", "release"),
                            text = m.str("text"),
                            markdown = m.strOrNull("markdown"),
                            timestamp = m.long("timestamp"),
                        )
                    }
                    val text = if (report == null) item.str("text") else ""
                    val assistant = AssistantEntry(
                        id = stableId(item, "assistant"),
                        timestamp = roundStart ?: ts,
                        thinking = item.str("thinking"),
                        // Completion rows stay compact: report `text` is task-detail data, not a second markdown body.
                        text = text,
                        replyParts = replyPartsOf(text),
                        tools = tools,
                        planCards = planCards,
                        taskCards = taskCards,
                        taskReports = listOfNotNull(report),
                        presented = mergedPresented,
                        cards = schedules,
                        error = item.strOrNull("error"),
                        stopReason = historyStopReason(item),
                        durationMs = usageDuration
                            ?: runCatching { ts - (roundStart ?: ts) }.getOrDefault(0).coerceAtLeast(0),
                        finalized = true,
                        metrics = metrics,
                        processSeqs = processSeqs,
                        processPending = processPending,
                        processCounts = processCounts,
                        processSummary = processSummary,
                        workerSummary = workerSummary,
                        workspaceChanges = workspaceChanges,
                        appMessages = appMessages,
                        citations = mergeDirectCitations(emptyList(), directCitations),
                    )
                    val prev = entries.lastOrNull() as? AssistantEntry
                    when {
                        prev != null && isReportOnlyAssistant(prev) -> {
                            entries[entries.lastIndex] = foldReportIntoReply(prev, assistant)
                        }
                        prev != null && report == null -> {
                            entries[entries.lastIndex] = mergeHistoryAssistants(prev, assistant, ts, usageDuration)
                        }
                        else -> entries.add(assistant)
                    }
                }
                else -> Unit
            }
        }
        foldTrailingReportOnly(entries)
        val live = keepLive?.takeIf { it.live }
        if (live != null) entries.add(live)
        val stats = payload.raw.obj("stats")
        return ChatState(
            entries = entries,
            schedules = payload.schedules,
            hasMore = payload.hasMore,
            beforeSeq = payload.beforeSeq,
            stats = SessionStats.fromHistory(stats),
            streamGeneration = generation,
        )
    }

    fun applyMode(state: ChatState, raw: JsonObject): ChatState {
        val mode = raw.obj("mode") ?: return state
        return state.copy(planModeActive = mode.bool("active"), planModePending = mode.bool("pending"))
    }

    /**
     * Keep composer, plan mode, and in-flight prompts when the transcript is
     * rebuilt from `/api/history`. History JSON does not include those fields.
     */
    fun adoptLocalSession(fresh: ChatState, preserved: ChatState): ChatState = fresh.copy(
        draft = preserved.draft,
        draftAttachments = preserved.draftAttachments,
        draftMentions = preserved.draftMentions,
        draftQuotes = preserved.draftQuotes,
        submitting = preserved.submitting,
        submitError = preserved.submitError,
        queued = preserved.queued,
        busy = preserved.busy,
        streamStatus = preserved.streamStatus,
        loadingHistory = false,
        loadingOlder = preserved.loadingOlder,
        historyError = null,
        planModeActive = preserved.planModeActive,
        planModePending = preserved.planModePending,
        todos = preserved.todos,
        approvals = preserved.approvals,
        questions = preserved.questions,
        planReviews = preserved.planReviews,
        notice = preserved.notice,
    )

    /**
     * Merge a history page into an already-shown transcript so a resume
     * refresh does not drop older rows or wipe the live assistant.
     */
    fun reconcileHistory(state: ChatState, payload: HistoryPayload): ChatState {
        val live = state.entries.lastOrNull() as? AssistantEntry
        val keepLive = live?.takeIf { it.live }
        val incoming = fromHistory(payload, state.streamGeneration, keepLive = keepLive)
        var next = adoptLocalSession(incoming, state)
        if (state.entries.isEmpty()) return next
        val byId = LinkedHashMap<String, ChatEntry>()
        for (entry in state.entries) byId[entry.id] = entry
        for (entry in incoming.entries) byId[entry.id] = entry
        val seen = HashSet<String>()
        val merged = ArrayList<ChatEntry>(state.entries.size + incoming.entries.size)
        for (entry in state.entries) {
            val updated = byId[entry.id] ?: continue
            merged.add(updated)
            seen.add(entry.id)
        }
        for (entry in incoming.entries) {
            if (seen.add(entry.id)) merged.add(entry)
        }
        next = next.copy(
            entries = merged,
            schedules = mergeSchedules(incoming.schedules, state.schedules),
        )
        if (state.entries.size > incoming.entries.size) {
            next = next.copy(hasMore = state.hasMore, beforeSeq = state.beforeSeq)
        }
        return next
    }

    fun prependHistory(
        state: ChatState,
        payload: HistoryPayload,
        pageBoundary: Int? = null,
    ): ChatState {
        val older = fromHistory(payload, state.streamGeneration, pageBoundary = pageBoundary)
        val existingIds = state.entries.asSequence().map { it.id }.toHashSet()
        val fresh = older.entries.filterNot { it.id in existingIds }
        val cursorStalled = payload.beforeSeq == state.beforeSeq || fresh.isEmpty()
        return state.copy(
            entries = fresh + state.entries,
            schedules = mergeSchedules(older.schedules, state.schedules),
            hasMore = payload.hasMore && !cursorStalled,
            beforeSeq = if (cursorStalled) state.beforeSeq else payload.beforeSeq,
            loadingOlder = false,
            historyError = null,
        )
    }

    /** Apply one SSE frame or local state event. */
    fun reduce(state: ChatState, event: ChatEvent, now: Long = System.currentTimeMillis()): ChatState {
        return when (event.type) {
            "user" -> applyUserEvent(state, event, now)
            "live-snapshot" -> applyLiveSnapshot(state, event, now)
            "turn-start" -> {
                val live = state.lastLive()
                val hasUserAfter = live != null && state.entries.dropWhile { it.id != live.id }.drop(1).any { it is UserEntry }
                val nextEntries = if (live != null && hasUserAfter) {
                    state.entries.map { if (it.id == live.id) live.copy(live = false, finalized = true, thinkingRunning = false) else it }
                } else state.entries
                state.copy(
                    entries = nextEntries,
                    stats = state.stats.start(event),
                    busy = true,
                    approvals = emptyList(),
                    questions = emptyList(),
                    planReviews = emptyList(),
                    notice = null,
                ).withLive { reopenLiveAssistant(it).copy(retryText = null) }
            }
            "step-start" -> state.copy(stats = state.stats.start(event))
            "retry" -> state.withLive {
                it.copy(retryText = "第 ${event.raw.int("attempt")}/${event.raw.int("max_attempts")} 次重试：${event.raw.str("reason")}")
            }
            "thinking-start" -> state.withLive { it.copy(thinkingRunning = true) }
            "thinking-delta" -> state.withLive { it.copy(thinking = it.thinking + event.delta, thinkingRunning = true) }
            "thinking-end" -> state.withLive { it.copy(thinkingRunning = false) }
            "text-delta" -> state.withLive { it.copy(text = it.text + event.delta) }
            "tool-start" -> state.withLive { a ->
                val existing = a.tools.any { it.id == event.toolCallId }
                val tools = if (existing) a.tools.map {
                    if (it.id == event.toolCallId) it.copy(name = event.toolName, args = event.args, running = true) else it
                } else a.tools + ToolUi(event.toolCallId.ifEmpty { "tool-${a.tools.size}" }, event.toolName, args = event.args, running = true)
                a.copy(tools = tools)
            }
            "tool-update" -> state.withLive { a ->
                a.copy(tools = a.tools.map {
                    if (it.id == event.toolCallId) it.copy(
                        name = event.toolName.ifEmpty { it.name },
                        content = event.delta.ifEmpty { event.raw.str("text").ifEmpty { it.content } },
                        args = if (event.args.size() > 0) event.args else it.args,
                    ) else it
                })
            }
            "tool-end" -> applyToolEnd(state, event)
            "context" -> state.copy(
                entries = withLatestAssistant(state.entries) { a ->
                    val metrics = TurnMetrics.applyContext(a.metrics, a.live, event.raw)
                    if (metrics == a.metrics) a else a.copy(metrics = metrics)
                },
                stats = state.stats.record(event),
            )
            "approval-ask" -> state.copy(
                approvals = state.approvals.filter { it.requestId != event.requestId } + ApprovalAsk(
                    event.requestId, event.toolName, event.permissions, event.justification,
                    event.command, event.rememberable,
                ),
                busy = true,
            )
            "approval-dismiss" -> state.copy(approvals = state.approvals.filter { it.requestId != event.requestId })
            "question-ask" -> state.copy(
                questions = state.questions.filter { it.requestId != event.requestId } + QuestionAsk(
                    event.requestId,
                    event.questions.mapIndexed { i, q -> if (q.id.isBlank()) q.copy(id = "q${i + 1}") else q },
                ),
                busy = true,
            )
            "plan-review-ask" -> state.copy(
                planReviews = state.planReviews.filter { it.requestId != event.requestId } + PlanReviewAsk(
                    event.requestId, event.plan, event.title, event.path,
                ),
                busy = true,
            )
            "mode" -> state.copy(planModeActive = event.active, planModePending = event.pending)
            "todo" -> state.copy(
                todos = event.todos,
                entries = updateLatestAssistant(state.entries) { a ->
                    val idx = a.tools.indexOfLast { it.name == "todo_write" }
                    if (idx >= 0) a.copy(tools = a.tools.mapIndexed { i, t -> if (i == idx) t.copy(todos = event.todos) else t })
                    else a
                },
            )
            "subagent" -> applySubagentEvent(state, event, settled = false)
            "subagent-settled" -> applySubagentEvent(state, event, settled = true)
            "subagent-summary" -> applyTaskStatus(state, event.agent?.let { taskIdOf(it) }, "completed")
            "subagent-report" -> applySubagentReport(state, event)
            "schedule-created" -> event.schedule?.let { s ->
                val schedules = mergeSchedules(state.schedules, listOf(s))
                state.copy(schedules = schedules, entries = state.entries + AssistantEntry(
                    id = "schedule-${s.id}-${now}",
                    timestamp = now,
                    cards = listOf(s),
                    finalized = true,
                ))
            } ?: state
            "schedule-trigger" -> {
                val schedule = event.schedule ?: ScheduleRecord(id = "reminder-${now}", title = "提醒", frequency = "已触发")
                val closed = state.entries.map { e ->
                    if (e is AssistantEntry && e.live && (e.text.isNotBlank() || e.tools.isNotEmpty())) e.copy(live = false, finalized = true) else e
                }
                state.copy(
                    schedules = mergeSchedules(state.schedules, listOf(schedule)),
                    entries = closed + ReminderEntry("reminder-${schedule.id}-${event.occurrenceAt ?: now}", schedule, event.occurrenceAt, schedule.prompt),
                )
            }
            "error" -> {
                val message = if (event.raw.strOrNull("log_path") != null) "${event.message}\n${event.raw.str("log_path")}" else event.message
                state.copy(
                    busy = false,
                    entries = updateLatestAssistant(state.entries) { it.copy(error = message, live = false, finalized = true) },
                )
            }
            "done" -> {
                val settled = state.entries.mapNotNull { e ->
                    if (e is AssistantEntry && e.live) {
                        val produced = e.text.isNotBlank() || e.tools.isNotEmpty()
                        val result = e.copy(
                            live = false,
                            finalized = true,
                            thinkingRunning = false,
                            durationMs = event.raw.get("duration_ms")?.let { runCatching { it.asLong }.getOrNull() }
                                ?: (now - e.timestamp).coerceAtLeast(1),
                            stopReason = settleStopReason(
                                current = e.stopReason,
                                produced = produced,
                                error = e.error,
                                doneReason = event.raw.strOrNull("stop_reason") ?: event.raw.strOrNull("stopReason"),
                            ),
                            metrics = TurnMetrics.applyDone(e.metrics, event.raw),
                        )
                        result.takeIf { it.hasVisibleContent() }
                    } else e
                }
                state.copy(
                    entries = settled,
                    busy = false,
                    approvals = emptyList(),
                    questions = emptyList(),
                    planReviews = emptyList(),
                    stats = state.stats.record(event),
                )
            }
            "compaction-start" -> {
                if (state.entries.any { it is CompactEntry && it.live }) state
                else state.copy(entries = state.entries + CompactEntry("compact-${state.streamGeneration}-${now}", now, live = true), busy = true)
            }
            "compaction-end" -> {
                val shadowed = event.raw.int("shadowed")
                val summary = event.raw.str("summary")
                state.copy(entries = state.entries.mapNotNull { e ->
                    if (e is CompactEntry && e.live) {
                        if (shadowed <= 0 && summary.isEmpty()) null
                        else e.copy(live = false, count = shadowed, summary = summary)
                    } else e
                })
            }
            "composer-draft" -> {
                val text = event.text.trim()
                if (text.isEmpty()) state else state.copy(draft = text)
            }
            "turn-end" -> state.copy(entries = updateLatestAssistant(state.entries) { if (it.live) it.copy(thinkingRunning = false) else it })
            "job" -> {
                val job = event.raw.obj("job") ?: return state
                val label = job.str("label").ifEmpty { job.str("kind", "后台任务") }
                val step = ToolUi(job.str("jobId", "job-${now}"), "job", title = label, content = job.str("output"), running = job.str("status") == "running")
                state.copy(entries = updateLatestAssistant(state.entries) { it.copy(tools = it.tools + step) })
            }
            else -> state
        }
    }

    private fun applyUserEvent(state: ChatState, event: ChatEvent, now: Long): ChatState {
        if (state.entries.any { it is UserEntry && it.serverId == event.id && event.id.isNotEmpty() }) return state
        val attachments = event.raw.arr("attachments").objects().map {
            AttachmentRef(it.str("name"), it.str("path"), it.get("size")?.let { s -> runCatching { s.asLong }.getOrNull() })
        }
        val plan = event.raw.bool("plan")
        var index = state.entries.lastIndex
        while (index >= 0) {
            val candidate = state.entries[index]
            if (candidate is AssistantEntry && candidate.live && !candidate.finalized &&
                candidate.text.isEmpty() && candidate.thinking.isEmpty() && candidate.tools.isEmpty()
            ) {
                index -= 1
                continue
            }
            break
        }
        val candidate = state.entries.getOrNull(index)
        if (candidate is UserEntry && candidate.serverId == null && candidate.text == event.text) {
            val updated = candidate.copy(
                serverId = event.id,
                attachments = attachments.ifEmpty { candidate.attachments },
                plan = candidate.plan || plan,
            )
            return state.copy(entries = state.entries.toMutableList().also { it[index] = updated })
        }
        val entry = UserEntry(
            id = if (event.id.isNotEmpty()) event.id else "user-${now}",
            text = event.text,
            timestamp = now,
            attachments = attachments,
            plan = plan,
            serverId = event.id.ifEmpty { null },
        )
        val settled = state.entries.map { existing ->
            if (existing is AssistantEntry && existing.live) {
                existing.copy(live = false, finalized = true, thinkingRunning = false)
            } else existing
        }
        return state.copy(entries = settled + entry)
    }

    private fun applyLiveSnapshot(state: ChatState, event: ChatEvent, now: Long): ChatState {
        val raw = event.raw
        val busy = raw.bool("busy")
        if (!busy) {
            return state.copy(busy = false, approvals = emptyList(), questions = emptyList(), planReviews = emptyList())
        }
        val thinking = raw.str("thinking")
        val text = raw.str("text")
        val tools = raw.arr("tools").objects().map { t ->
            ToolUi(
                id = t.str("tool_call_id").ifEmpty { "tool-${t.hashCode()}" },
                name = t.str("tool_name"),
                args = t.obj("args") ?: JsonObject(),
                content = t.str("content"),
                isError = t.bool("is_error"),
                running = t.bool("running", true),
                todos = parseTodos(t.obj("details")),
                citations = t.obj("details")?.let { parseCitations(it.arr("citations")) } ?: emptyList(),
            )
        }
        val approvals = raw.arr("approvals").objects().map { a ->
            ApprovalAsk(
                a.str("request_id"), a.str("tool_name"), a.str("permissions"),
                a.str("justification"), a.strOrNull("command"), a.bool("rememberable"),
            )
        }
        val questions = raw.arr("questions").objects().map { q ->
            QuestionAsk(
                q.str("request_id"),
                q.arr("questions").objects().mapIndexed { i, spec ->
                    val parsed = QuestionSpec.fromJson(spec)
                    if (parsed.id.isBlank()) parsed.copy(id = "q${i + 1}") else parsed
                },
            )
        }
        val reviews = raw.arr("plan_reviews").objects().map {
            PlanReviewAsk(it.str("request_id"), it.str("plan"), it.str("title"), it.strOrNull("path"))
        }
        val liveIndex = state.entries.indexOfLast { it is AssistantEntry && it.live }
        val stale = liveIndex >= 0 && state.entries.drop(liveIndex + 1).any { it is UserEntry }
        val baseEntries = if (stale) {
            state.entries.map { existing ->
                if (existing is AssistantEntry && existing.live) {
                    existing.copy(live = false, finalized = true, thinkingRunning = false)
                } else existing
            }
        } else state.entries
        val existingIndex = if (stale) -1 else liveIndex
        val base = if (existingIndex >= 0) baseEntries[existingIndex] as AssistantEntry
        else AssistantEntry("live-${state.streamGeneration}-${now}", now)
        val hydrated = reopenLiveAssistant(base).copy(
            thinking = thinking, thinkingRunning = thinking.isNotEmpty() || tools.any { it.running },
            text = text, tools = tools,
            citations = mergeDirectCitations(base.citations, tools.flatMap { it.citations }),
        )
        val entries = if (existingIndex >= 0) baseEntries.toMutableList().also { it[existingIndex] = hydrated }
        else baseEntries + hydrated
        return state.copy(
            entries = entries,
            busy = true,
            approvals = approvals,
            questions = questions,
            planReviews = reviews,
            todos = tools.lastOrNull { it.name == "todo_write" }?.todos?.takeIf { it.isNotEmpty() } ?: state.todos,
        )
    }

    private fun applyToolEnd(state: ChatState, event: ChatEvent): ChatState {
        val details = event.details
        val todos = parseTodos(details)
        val toolCitations = details?.let { parseCitations(it.arr("citations")) } ?: emptyList()
        val planCard: PlanCard?
        val newTasks = ArrayList<TaskCard>()
        val files = ArrayList<PresentedFile>()
        var schedule: ScheduleRecord? = null
        if (details != null) {
            val plan = details.strOrNull("plan")
            planCard = if (!plan.isNullOrEmpty() || event.toolName == "exit_plan_mode") {
                PlanCard("plan-${event.toolCallId}", details.str("title", "计划"), details.strOrNull("path"), plan)
            } else null
            details.obj("taskCard")?.let { c -> TaskCard.fromJson(c).takeIf { it.taskId > 0 }?.let { newTasks.add(it) } }
            details.arr("taskCards").objects().forEach { c -> TaskCard.fromJson(c).takeIf { it.taskId > 0 }?.let { newTasks.add(it) } }
            if (event.toolName == "present" || details.arr("files").size() > 0) {
                details.arr("files").objects().forEach { f ->
                    presentedFileFrom(f)?.let { files.add(it) }
                }
            }
            details.obj("schedule")?.let { schedule = ScheduleRecord.fromJson(it) }
        } else {
            planCard = null
        }
        return state.withLive { a ->
            val existing = a.tools.any { it.id == event.toolCallId }
            val updatedTools = if (existing) a.tools.map {
                if (it.id == event.toolCallId) it.copy(
                    name = event.toolName.ifEmpty { it.name },
                    content = event.content.ifEmpty { it.content },
                    isError = event.isError,
                    running = false,
                    todos = if (todos.isNotEmpty()) todos else it.todos,
                    citations = if (toolCitations.isNotEmpty()) toolCitations else it.citations,
                ) else it
            } else a.tools + ToolUi(
                event.toolCallId.ifEmpty { "tool-${a.tools.size}" }, event.toolName,
                content = event.content, isError = event.isError, running = false, todos = todos,
                citations = toolCitations,
            )
            var next = a.copy(
                tools = updatedTools,
                planCards = if (planCard != null && a.planCards.none { it.id == planCard.id }) a.planCards + planCard else a.planCards,
                taskCards = mergeTaskCards(a.taskCards, newTasks),
                presented = mergePresentedFiles(a.presented, files),
                cards = schedule?.let { if (a.cards.any { c -> c.id == it.id }) a.cards else a.cards + it } ?: a.cards,
                citations = mergeDirectCitations(a.citations, toolCitations),
            )
            next
        }.let { s ->
            var next = s
            if (todos.isNotEmpty()) next = next.copy(todos = todos)
            if (schedule != null) next = next.copy(schedules = mergeSchedules(next.schedules, listOf(schedule)))
            next
        }
    }

    private fun applySubagentEvent(state: ChatState, event: ChatEvent, settled: Boolean): ChatState {
        val agent = event.agent ?: return state
        val taskId = taskIdOf(agent) ?: return state
        val status = if (settled) {
            when (agent.str("stopReason")) {
                "completed" -> "completed"
                "interrupted" -> "interrupted"
                "timeout" -> "interrupted"
                "" -> "sleeping"
                else -> "failed"
            }
        } else if (agent.str("event") == "waiting-user") "waiting_user"
        else when (val rawStatus = agent.str("status", "running")) {
            "working" -> "running"
            else -> rawStatus
        }
        val existing = state.allTasks.firstOrNull { it.taskId == taskId }
        if (!settled) {
            val modeOnly = agent.str("event") == "mode"
            if (existing != null && isDraftTaskStatus(existing.status)) {
                if (!startsDraftTask(agent)) return state
                val text = agent.str("task").ifBlank { if (agent.str("event") == "message") agent.str("text") else "" }
                return upsertTaskCard(state, existing.copy(
                    status = status,
                    task = text.ifBlank { existing.task },
                    title = agent.str("title").ifBlank { taskFirstLine(text).ifEmpty { existing.title } },
                    subAgentId = agent.int("subAgentId").takeIf { it > 0 } ?: existing.subAgentId,
                    subAgentName = agent.str("name").ifBlank { existing.subAgentName },
                    sessionId = agent.strOrNull("childId")?.takeIf { it.isNotBlank() } ?: existing.sessionId,
                    capability = agent.strOrNull("capability") ?: existing.capability,
                    capabilityApp = agent.strOrNull("capabilityApp") ?: existing.capabilityApp,
                ))
            }
            // A mode change on a task without a worker session (a draft) is not activity.
            if (existing == null && modeOnly && agent.str("childId").isBlank()) return state
        }
        val lateText = if (existing != null && existing.task.isBlank() && agent.str("event") == "message") {
            agent.str("task").ifBlank { agent.str("text") }
        } else ""
        val card = existing?.copy(
            status = status,
            task = lateText.ifBlank { existing.task },
            title = if (lateText.isBlank()) existing.title
            else agent.str("title").ifBlank { taskFirstLine(lateText) },
            capability = agent.strOrNull("capability") ?: existing.capability,
            capabilityApp = agent.strOrNull("capabilityApp") ?: existing.capabilityApp,
        ) ?: TaskCard(
            taskId = taskId,
            subAgentId = agent.int("subAgentId"),
            subAgentName = agent.str("name", "子智能体"),
            task = if (isDraftTaskStatus(status)) agent.str("task") else agent.str("task", "任务 #$taskId"),
            title = agent.str("title"),
            status = status,
            capability = agent.strOrNull("capability"),
            capabilityApp = agent.strOrNull("capabilityApp"),
        )
        return upsertTaskCard(state, card)
    }

    private fun applySubagentReport(state: ChatState, event: ChatEvent): ChatState {
        val taskId = event.taskId ?: event.taskReport?.taskId
        val report = event.taskReport
        val status = when (report?.status) {
            "failed" -> "failed"
            "interrupted" -> "interrupted"
            else -> "completed"
        }
        var next = if (taskId != null) applyTaskStatus(state, taskId, status) else state
        val assistant = AssistantEntry(
            id = "report-${taskId ?: System.nanoTime()}",
            timestamp = System.currentTimeMillis(),
            text = if (report == null) event.summary else "",
            taskReports = listOfNotNull(report),
            presented = mergePresentedFiles(emptyList(), stampPresentedTaskId(event.files, taskId)),
            finalized = true,
            stopReason = "stop",
        )
        if (next.allTasks.none { it.taskId == (taskId ?: -1) } && taskId != null) {
            // Older events may not carry a dispatch card; still show the task row.
            next = upsertTaskCard(
                next,
                TaskCard(
                    taskId = taskId,
                    task = report?.task.orEmpty().ifEmpty { report?.title.orEmpty() },
                    title = report?.shortTitle.orEmpty(),
                    subAgentName = report?.subAgentName.orEmpty(),
                    status = status,
                ),
            )
        }
        val cleaned = next.entries.filterNot { entry ->
            if (entry.id == assistant.id) return@filterNot true
            val live = entry as? AssistantEntry
            live != null && live.live && live.text.isEmpty() && live.tools.isEmpty() &&
                live.thinking.isEmpty() && live.taskCards.isEmpty()
        }
        return next.copy(entries = cleaned + assistant)
    }

    private fun applyTaskStatus(state: ChatState, taskId: Int?, status: String): ChatState {
        if (taskId == null) return state
        val existing = state.allTasks.firstOrNull { it.taskId == taskId } ?: return state
        return upsertTaskCard(state, existing.copy(status = status))
    }

    private fun upsertTaskCard(state: ChatState, card: TaskCard): ChatState {
        val entries = state.entries.map { entry ->
            if (entry is AssistantEntry) {
                val idx = entry.taskCards.indexOfFirst { it.taskId == card.taskId }
                if (idx >= 0) {
                    if (entry.taskCards[idx] == card) entry
                    else entry.copy(taskCards = entry.taskCards.toMutableList().also { it[idx] = card })
                } else entry
            } else entry
        }
        if (entries.any { e -> e is AssistantEntry && e.taskCards.any { it.taskId == card.taskId } }) {
            return state.copy(entries = entries)
        }
        // Put new agent-only cards on the live/latest assistant.
        val list = entries.toMutableList()
        val idx = list.indexOfLast { it is AssistantEntry && it.live }.let { if (it >= 0) it else list.indexOfLast { it is AssistantEntry } }
        if (idx >= 0) {
            val a = list[idx] as AssistantEntry
            list[idx] = a.copy(taskCards = a.taskCards + card)
            return state.copy(entries = list)
        }
        list.add(AssistantEntry("task-${card.taskId}", System.currentTimeMillis(), taskCards = listOf(card), finalized = true))
        return state.copy(entries = list)
    }

    private fun withLatestAssistant(
        entries: List<ChatEntry>,
        transform: (AssistantEntry) -> AssistantEntry,
    ): List<ChatEntry> {
        val live = entries.indexOfLast { it is AssistantEntry && it.live && !it.finalized }
        val index = if (live >= 0) live else entries.indexOfLast { it is AssistantEntry }
        if (index < 0) return entries
        val current = entries[index] as AssistantEntry
        val next = transform(current)
        if (next == current) return entries
        return entries.toMutableList().also { it[index] = next }
    }

    private fun parseWorkspaceChanges(raw: JsonObject?): List<WorkspaceChangesView> {
        if (raw == null) return emptyList()
        val files = raw.arr("files").objects().mapNotNull { f ->
            val path = f.str("path")
            if (path.isBlank()) return@mapNotNull null
            WorkspaceChangedFileView(
                path = path,
                display = f.str("display").ifEmpty { path },
                added = f.int("added"),
                deleted = f.int("deleted"),
                binary = f.bool("binary"),
                oversized = f.bool("oversized"),
            )
        }
        if (files.isEmpty()) return emptyList()
        return listOf(
            WorkspaceChangesView(
                turn = raw.int("turn"),
                cwd = raw.str("cwd"),
                files = files,
                total = if (raw.has("total")) raw.int("total") else files.size,
                added = if (raw.has("added")) raw.int("added") else files.sumOf { it.added },
                deleted = if (raw.has("deleted")) raw.int("deleted") else files.sumOf { it.deleted },
            ),
        )
    }

    private fun ChatState.withLive(transform: (AssistantEntry) -> AssistantEntry): ChatState {
        val list = entries.toMutableList()
        val idx = list.indexOfLast { it is AssistantEntry && it.live }
        if (idx >= 0 && list.drop(idx + 1).any { it is UserEntry }) {
            for (i in list.indices) {
                val existing = list[i]
                if (existing is AssistantEntry && existing.live) {
                    list[i] = existing.copy(live = false, finalized = true, thinkingRunning = false)
                }
            }
            val base = AssistantEntry("live-${streamGeneration}-${System.nanoTime()}", System.currentTimeMillis(), live = true)
            list.add(transform(base))
        } else if (idx >= 0) {
            list[idx] = transform(list[idx] as AssistantEntry)
        } else {
            val base = AssistantEntry("live-${streamGeneration}-${System.nanoTime()}", System.currentTimeMillis(), live = true)
            list.add(transform(base))
        }
        return copy(entries = list)
    }

    private fun ChatState.lastLive(): AssistantEntry? = entries.lastOrNull { it is AssistantEntry && it.live } as? AssistantEntry

    private fun updateLatestAssistant(entries: List<ChatEntry>, transform: (AssistantEntry) -> AssistantEntry): List<ChatEntry> {
        val idx = entries.indexOfLast { it is AssistantEntry && it.live }.let { if (it >= 0) it else entries.indexOfLast { it is AssistantEntry } }
        if (idx < 0) return entries
        return entries.toMutableList().also { it[idx] = transform(it[idx] as AssistantEntry) }
    }

    /**
     * Settled worker completion with no lead reply yet. Continue-mode reports
     * land here until the following short answer folds them in.
     */
    private fun isReportOnlyAssistant(assistant: AssistantEntry): Boolean =
        assistant.taskReports.isNotEmpty() &&
            assistant.text.isBlank() &&
            assistant.thinking.isBlank() &&
            assistant.tools.isEmpty() &&
            assistant.taskCards.isEmpty() &&
            assistant.planCards.isEmpty() &&
            assistant.cards.isEmpty() &&
            assistant.appMessages.isEmpty() &&
            assistant.workerSummary == null

    /** Keep the lead reply's process, metrics and text; take the completion card. */
    private fun foldReportIntoReply(reportRow: AssistantEntry, reply: AssistantEntry): AssistantEntry =
        reply.copy(
            taskReports = mergeTaskReports(reportRow.taskReports, reply.taskReports),
            presented = mergePresentedFiles(reportRow.presented, reply.presented),
            workspaceChanges = reportRow.workspaceChanges + reply.workspaceChanges,
            citations = mergeDirectCitations(reportRow.citations, reply.citations),
        )

    private fun foldTrailingReportOnly(entries: MutableList<ChatEntry>) {
        val last = entries.lastOrNull() as? AssistantEntry ?: return
        val prior = entries.getOrNull(entries.size - 2) as? AssistantEntry ?: return
        if (!isReportOnlyAssistant(last)) return
        if (last.taskReports.none { report -> prior.taskCards.any { it.taskId == report.taskId } }) return
        entries.removeAt(entries.lastIndex)
        entries[entries.lastIndex] = foldReportIntoReply(last, prior)
    }

    private fun mergeHistoryAssistants(
        prev: AssistantEntry,
        incoming: AssistantEntry,
        ts: Long,
        usageDuration: Long?,
    ): AssistantEntry {
        val groupWall = (ts - prev.timestamp).coerceAtLeast(0)
        val processCounts = prev.processCounts.adding(incoming.processCounts)
        return prev.copy(
            thinking = listOf(prev.thinking, incoming.thinking).filter { it.isNotBlank() }.joinToString("\n"),
            text = listOf(prev.text, incoming.text).filter { it.isNotBlank() }.joinToString("\n"),
            replyParts = mergeReplyParts(prev, incoming),
            tools = prev.tools + incoming.tools,
            planCards = if (incoming.planCards.isNotEmpty()) incoming.planCards else prev.planCards,
            taskCards = mergeTaskCards(prev.taskCards, incoming.taskCards),
            taskReports = mergeTaskReports(prev.taskReports, incoming.taskReports),
            presented = mergePresentedFiles(prev.presented, incoming.presented),
            cards = mergeSchedules(prev.cards, incoming.cards),
            error = incoming.error ?: prev.error,
            stopReason = preferStopReason(prev.stopReason, incoming.stopReason),
            durationMs = when {
                groupWall > 0 -> groupWall
                usageDuration != null -> usageDuration
                else -> prev.durationMs
            },
            metrics = TurnMetrics.addMetrics(prev.metrics, incoming.metrics ?: AssistantMetrics()),
            processSeqs = (prev.processSeqs + incoming.processSeqs).distinct(),
            processPending = prev.processPending || incoming.processPending,
            processCounts = processCounts,
            processSummary = processCounts.formatted(),
            workerSummary = incoming.workerSummary ?: prev.workerSummary,
            citations = mergeDirectCitations(prev.citations, incoming.citations),
            workspaceChanges = (prev.workspaceChanges + incoming.workspaceChanges)
                .distinctBy { "${it.turn}|${it.cwd}|${it.added}|${it.deleted}|${it.files.size}" },
            appMessages = (prev.appMessages + incoming.appMessages).distinctBy { it.id },
        )
    }

    private fun mergeTaskReports(old: List<TaskReportCard>, incoming: List<TaskReportCard>): List<TaskReportCard> {
        val result = old.toMutableList()
        for (report in incoming) {
            if (result.none { it.taskId == report.taskId }) result.add(report)
        }
        return result
    }

    private fun mergeTaskCards(old: List<TaskCard>, incoming: List<TaskCard>): List<TaskCard> {
        val result = old.toMutableList()
        for (card in incoming) {
            val idx = result.indexOfFirst { it.taskId == card.taskId }
            if (idx >= 0) result[idx] = card else result.add(card)
        }
        return result
    }

    private fun mergeSchedules(a: List<ScheduleRecord>, b: List<ScheduleRecord>): List<ScheduleRecord> {
        val map = LinkedHashMap<String, ScheduleRecord>()
        (a + b).forEach { map[it.id.ifEmpty { it.title + it.prompt }] = it }
        return map.values.toList()
    }

    private fun taskIdOf(agent: JsonObject): Int? =
        if (agent.has("taskId")) agent.int("taskId") else if (agent.has("task_id")) agent.int("task_id") else null

    private fun parseTodos(details: JsonObject?): List<TodoItem> =
        details?.arr("todos")?.objects()?.map {
            TodoItem(it.str("id"), it.str("content"), it.str("status", "pending"))
        }?.takeIf { it.isNotEmpty() } ?: emptyList()

    private fun parseAttachments(item: JsonObject): List<AttachmentRef> =
        item.arr("attachments").objects().mapNotNull {
            val path = it.str("path")
            val name = it.str("name").ifEmpty { path.substringAfterLast('/').substringAfterLast('\\') }
            if (path.isEmpty() && name.isEmpty()) null
            else AttachmentRef(name, path, it.get("size")?.let { s -> runCatching { s.asLong }.getOrNull() })
        }
}

internal fun historyStopReason(item: JsonObject): String {
    val explicit = item.str("stopReason")
    if (explicit == "aborted" || explicit == "interrupted" || explicit == "error") return explicit
    if (item.bool("interrupted")) return "aborted"
    return explicit.ifEmpty { "stop" }
}

internal fun preferStopReason(current: String, incoming: String): String {
    fun rank(reason: String) = when (reason) {
        "aborted" -> 4
        "interrupted" -> 3
        "error" -> 2
        "stop", "tool", "end_turn", "" -> 0
        else -> 1
    }
    return if (rank(current) >= rank(incoming)) current else incoming
}

internal fun settleStopReason(
    current: String,
    produced: Boolean,
    error: String?,
    doneReason: String?,
): String {
    if (current == "aborted" || current == "interrupted") return current
    if (doneReason == "aborted" || error?.contains("abort", ignoreCase = true) == true) return "aborted"
    if (doneReason == "interrupted") return "interrupted"
    if (current == "error") return "error"
    return if (produced || error == null) "stop" else "error"
}

