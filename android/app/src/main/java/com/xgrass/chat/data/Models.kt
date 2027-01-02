package com.xgrass.chat.data

import com.google.gson.JsonArray
import com.google.gson.JsonElement
import com.google.gson.JsonObject
import com.google.gson.JsonParser

/** Where a node data-plane error originated. Only NODE auth errors may affect a key. */
enum class ErrorSource { NODE, RELAY_TICKET, NETWORK, TLS, CLIENT }

/** Request stage that produced an error (never contains credentials). */
enum class RequestPhase { DISCOVERY, TLS, AUTH, BUSINESS, SSE, ATTACHMENT }

/**
 * Error from a node data-plane call. 401/403 from NODE are explicit auth
 * outcomes; relay-ticket, network, TLS and client errors are never treated as
 * proof that a saved node key is invalid.
 */
class HarnessError(
    message: String,
    val status: Int? = null,
    val code: String = "error",
    val network: Boolean = false,
    val aborted: Boolean = false,
    val stale: Boolean = false,
    val certificate: Boolean = false,
    val certificatePem: String? = null,
    val source: ErrorSource = ErrorSource.NODE,
    val phase: RequestPhase = RequestPhase.BUSINESS,
    /** Underlying status/code for wrapper errors such as relay ticket failures. */
    val upstreamStatus: Int? = null,
    val upstreamCode: String? = null,
) : Exception(message) {
    /** True only for a direct node rejection of the bearer credential. */
    val isNodeAuthRejected: Boolean
        get() = status == 401 && source == ErrorSource.NODE && code != "relay_ticket_failed"

    /** Permission/origin refusal: never clears a saved key or tears down a session. */
    val isNodeForbidden: Boolean
        get() = status == 403 && source == ErrorSource.NODE
}

/** Error from the Server control plane. */
class ServerError(
    message: String,
    val status: Int? = null,
    val code: String = "error",
    val network: Boolean = false,
    val source: String = "server",
    val phase: String = "server",
) : Exception(message)

/** Unauthenticated Server `/health` probe result. */
data class HealthResult(
    val ok: Boolean,
    val latencyMs: Long = 0,
    val error: String? = null,
)

data class ServerUser(
    val id: String,
    val email: String,
    val createdAt: String = "",
    val role: String = "user",
)

data class ServerAuth(
    val user: ServerUser,
    val token: String,
    val sessionId: String = "",
    val expiresAt: String = "",
)

data class ServerMe(
    val user: ServerUser,
    val sessionId: String = "",
    val kind: String = "",
)

data class ClaimedKey(
    val id: String,
    val name: String,
    val harnessId: String,
    val token: String,
    val lastSeen: String? = null,
    val local: Boolean = false,
    val harnessName: String? = null,
    val relayStatus: String? = null,
    val relayEndpoint: String? = null,
    val relayPolicyEpoch: Long = 0,
) {
    val displayName: String
        get() = harnessName?.trim()?.takeIf { it.isNotEmpty() }
            ?: name.trim().takeIf { it.isNotEmpty() }
            ?: "Xgrass Node"
}

/** Raw value of a freshly created node key; shown once and never persisted here. */
data class CreatedNodeKey(
    val id: String,
    val name: String,
    val token: String,
)

/** Metadata for a node-managed API key. The plaintext token is never returned. */
data class NodeKeyMeta(
    val id: String,
    val name: String,
    val default: Boolean = false,
    val revokedAt: String? = null,
) {
    val revoked: Boolean get() = !revokedAt.isNullOrBlank()
}

data class RelaySessionCreated(
    val id: String,
    val accessToken: String,
    val expiresAt: String?,
    val renewAfter: String?,
)

data class RelaySessionRenewed(
    val id: String,
    val accessToken: String,
    val expiresAt: String?,
    val renewAfter: String?,
)

data class DeviceInfo(
    val id: String,
    val platform: String = "android",
    val deviceId: String = "",
    val pushProvider: String = "none",
    val lastSeen: String? = null,
)

data class NodeMeta(
    val harnessId: String,
    val protocolVersion: Int,
    val capabilities: Map<String, Boolean>,
    val provider: String = "",
    val model: String = "",
    val workdir: String = "",
    val thinking: String = "",
    val permission: String = "",
    val schedules: Int = 0,
    val raw: JsonObject = JsonObject(),
)

data class AttachmentRef(
    val name: String,
    val path: String,
    val size: Long? = null,
    val previewUrl: String? = null,
)

data class PendingAttachment(
    val name: String,
    val bytes: ByteArray,
    val mime: String? = null,
    val uri: String? = null,
)

data class ReminderRef(
    val scheduleId: String? = null,
    val title: String? = null,
    val occurrenceAt: Any? = null,
    val prompt: String? = null,
)

data class ScheduleRecord(
    val id: String = "",
    val title: String = "",
    val prompt: String = "",
    val rrule: String = "",
    val target: String = "",
    val frequency: String = "",
    val timeZone: String = "",
    val createdAt: Long = 0,
    val updatedAt: Long = 0,
    val nextAt: Long? = null,
    val lastFiredAt: Long? = null,
    val lastOccurrenceAt: Long? = null,
    val paused: Boolean = false,
) {
    companion object {
        fun fromJson(o: JsonObject) = ScheduleRecord(
            id = o.str("id"),
            title = o.str("title"),
            prompt = o.str("prompt"),
            rrule = o.str("rrule"),
            target = o.str("target"),
            frequency = o.str("frequency"),
            timeZone = o.str("timeZone"),
            createdAt = o.long("createdAt"),
            updatedAt = o.long("updatedAt"),
            nextAt = o.get("nextAt")?.takeIf { !it.isJsonNull }?.let { runCatching { it.asLong }.getOrNull() },
            lastFiredAt = o.get("lastFiredAt")?.takeIf { !it.isJsonNull }?.let { runCatching { it.asLong }.getOrNull() },
            lastOccurrenceAt = o.get("lastOccurrenceAt")?.takeIf { !it.isJsonNull }?.let { runCatching { it.asLong }.getOrNull() },
            paused = o.bool("paused"),
        )
    }
}

data class TodoItem(
    val id: String,
    val content: String,
    val status: String = "pending",
)

data class QuestionOption(val label: String, val description: String? = null)

data class QuestionSpec(
    val id: String,
    val question: String,
    val header: String? = null,
    val options: List<QuestionOption> = emptyList(),
    val multiSelect: Boolean = false,
) {
    companion object {
        fun fromJson(o: JsonObject) = QuestionSpec(
            id = o.str("id"),
            question = o.str("question"),
            header = o.strOrNull("header"),
            options = o.arr("options").objects().map {
                QuestionOption(it.str("label"), it.strOrNull("description"))
            },
            multiSelect = o.bool("multi_select"),
        )
    }
}

data class QuestionAnswer(val id: String, val selected: List<String>)

data class ApprovalAsk(
    val requestId: String,
    val toolName: String,
    val permissions: String,
    val justification: String,
    val command: String? = null,
    val rememberable: Boolean = false,
)

data class QuestionAsk(val requestId: String, val questions: List<QuestionSpec>)

data class PlanReviewAsk(
    val requestId: String,
    val plan: String,
    val title: String,
    val path: String? = null,
)

data class PlanCard(
    val id: String,
    val title: String,
    val path: String? = null,
    val plan: String? = null,
)

data class TaskCard(
    val taskId: Int,
    val sessionId: String? = null,
    val subAgentId: Int = 0,
    val subAgentName: String = "",
    val classId: Int = 0,
    val className: String = "",
    val task: String = "",
    val title: String = "",
    val status: String = "pending",
    val capability: String? = null,
    val capabilityApp: String? = null,
    /** RFC 3339 or epoch millis, as sent by the node. */
    val createdAt: String? = null,
) {
    companion object {
        fun fromJson(o: JsonObject) = TaskCard(
            taskId = o.int("taskId", o.int("task_id")),
            sessionId = o.strOrNull("sessionId") ?: o.strOrNull("session_id"),
            subAgentId = o.int("subAgentId", o.int("sub_agent_id")),
            subAgentName = o.str("subAgentName", o.str("sub_agent_name")),
            classId = o.int("classId", o.int("class_id")),
            className = o.str("className", o.str("class_name")),
            task = o.str("task"),
            title = o.str("title"),
            status = o.str("status", "pending"),
            capability = o.strOrNull("capability"),
            capabilityApp = o.strOrNull("capabilityApp"),
            createdAt = o.strOrNull("createdAt"),
        )
    }
}

/** One numbered web or knowledge-base source shared by an answer. */
data class Citation(
    val index: Int,
    val kind: String = "web",
    val title: String? = null,
    val url: String? = null,
    val snippet: String? = null,
    val published: String? = null,
    val host: String? = null,
    val siteName: String? = null,
    val image: String? = null,
    val filename: String? = null,
    val docId: String? = null,
    val pageNo: Int? = null,
    val titlePath: List<String> = emptyList(),
)

fun citationFromJson(o: JsonObject): Citation? {
    val index = o.intOrNull("index") ?: return null
    if (index <= 0) return null
    val url = o.strOrNull("url")
    val kind = o.str("kind").ifBlank { if (!url.isNullOrBlank()) "web" else "" }
    if (kind.isBlank()) return null
    return Citation(
        index = index,
        kind = kind,
        title = o.strOrNull("title"),
        url = url,
        snippet = o.strOrNull("snippet"),
        published = o.strOrNull("published"),
        host = o.strOrNull("host"),
        siteName = o.strOrNull("siteName"),
        image = o.strOrNull("image"),
        filename = o.strOrNull("filename"),
        docId = o.strOrNull("docId"),
        pageNo = o.intOrNull("pageNo")?.takeIf { it > 0 },
        titlePath = o.arr("titlePath").strings().map { it.trim() }.filter { it.isNotEmpty() },
    )
}

fun parseCitations(arr: JsonArray): List<Citation> {
    val seen = HashSet<Int>()
    val out = ArrayList<Citation>()
    for (o in arr.objects()) {
        val c = citationFromJson(o) ?: continue
        if (seen.add(c.index)) out.add(c)
    }
    out.sortBy { it.index }
    return out
}

data class TaskReportCard(
    val taskId: Int,
    val subAgentName: String = "",
    val task: String = "",
    val shortTitle: String? = null,
    val title: String? = null,
    val summary: String = "",
    val status: String = "completed",
    val citations: List<Citation> = emptyList(),
) {
    companion object {
        fun fromJson(o: JsonObject) = TaskReportCard(
            taskId = o.int("taskId", o.int("task_id")),
            subAgentName = o.str("subAgentName"),
            task = o.str("task"),
            shortTitle = o.strOrNull("shortTitle"),
            title = o.strOrNull("title"),
            summary = o.str("summary"),
            status = o.str("status", "completed"),
            citations = parseCitations(o.arr("citations")),
        )
    }
}

data class PresentedFile(
    val path: String,
    val description: String? = null,
    val taskId: Int? = null,
)

fun presentedFileFrom(o: JsonObject): PresentedFile? {
    val path = o.str("path").trim()
    if (path.isEmpty()) return null
    val taskId = o.intOrNull("taskId")?.takeIf { it > 0 }
    return PresentedFile(path, o.strOrNull("description"), taskId)
}

data class WorkerSummaryCard(
    val title: String? = null,
    val summary: String = "",
    val files: List<PresentedFile> = emptyList(),
    val citations: List<Citation> = emptyList(),
)

data class WorkspaceChangedFileView(
    val path: String,
    val display: String = "",
    val added: Int = 0,
    val deleted: Int = 0,
    val binary: Boolean = false,
    val oversized: Boolean = false,
)

data class WorkspaceChangesView(
    val turn: Int = 0,
    val cwd: String = "",
    val files: List<WorkspaceChangedFileView> = emptyList(),
    val total: Int = 0,
    val added: Int = 0,
    val deleted: Int = 0,
)

data class AppMessageView(
    val id: String,
    val appKey: String = "",
    val appId: String = "",
    val appName: String = "",
    val appIcon: String? = null,
    val appChannel: String = "release",
    val text: String = "",
    val markdown: String? = null,
    val timestamp: Long = 0,
)

/** One knowledge-base page fetched on demand for the in-app reader. */
data class KbPage(
    val filename: String = "",
    val page: Int = 0,
    val pageCount: Int? = null,
    val titlePath: List<String> = emptyList(),
    val text: String = "",
) {
    companion object {
        fun fromJson(o: JsonObject) = KbPage(
            filename = o.str("filename"),
            page = o.int("page"),
            pageCount = o.intOrNull("pageCount")?.takeIf { it > 0 },
            titlePath = o.arr("titlePath").strings().map { it.trim() }.filter { it.isNotEmpty() },
            text = o.str("text"),
        )
    }
}

/** Per-turn usage folded from history `usage`, live `context` notes and the `done` fallback. */
data class AssistantMetrics(
    val inputTokens: Long = 0,
    val outputTokens: Long = 0,
    val cacheReadTokens: Long = 0,
    val cacheWriteTokens: Long = 0,
    /** Null when the provider did not report a total; metricsTotalTokens then sums buckets. */
    val totalTokens: Long? = null,
    val provider: String? = null,
    val model: String? = null,
    val firstTokenMs: Long? = null,
    val decodeMs: Long? = null,
)

data class ChatEvent(
    val type: String,
    val id: String = "",
    val text: String = "",
    val delta: String = "",
    val toolCallId: String = "",
    val toolName: String = "",
    val args: JsonObject = JsonObject(),
    val content: String = "",
    val isError: Boolean = false,
    val details: JsonObject? = null,
    val requestId: String = "",
    val permissions: String = "",
    val justification: String = "",
    val command: String? = null,
    val rememberable: Boolean = false,
    val questions: List<QuestionSpec> = emptyList(),
    val plan: String = "",
    val title: String = "",
    val path: String? = null,
    val active: Boolean = false,
    val pending: Boolean = false,
    val todos: List<TodoItem> = emptyList(),
    val schedule: ScheduleRecord? = null,
    val occurrenceAt: Long? = null,
    val taskId: Int? = null,
    val taskReport: TaskReportCard? = null,
    val files: List<PresentedFile> = emptyList(),
    val summary: String = "",
    val agent: JsonObject? = null,
    val message: String = "",
    val turn: Int? = null,
    val snapshot: JsonObject? = null,
    val raw: JsonObject = JsonObject(),
) {
    companion object {
        fun parse(raw: JsonObject): ChatEvent? {
            val type = raw.str("type")
            if (type.isEmpty()) return null
            return ChatEvent(
                type = type,
                id = raw.str("id"),
                text = raw.str("text"),
                delta = raw.str("delta"),
                toolCallId = raw.str("tool_call_id"),
                toolName = raw.str("tool_name"),
                args = raw.obj("args") ?: JsonObject(),
                content = raw.str("content"),
                isError = raw.bool("is_error"),
                details = raw.obj("details"),
                requestId = raw.str("request_id"),
                permissions = raw.str("permissions"),
                justification = raw.str("justification"),
                command = raw.strOrNull("command"),
                rememberable = raw.bool("rememberable"),
                questions = raw.arr("questions").objects().map { QuestionSpec.fromJson(it) },
                plan = raw.str("plan"),
                title = raw.str("title"),
                path = raw.strOrNull("path"),
                active = raw.bool("active"),
                pending = raw.bool("pending"),
                todos = raw.arr("todos").objects().map {
                    TodoItem(it.str("id"), it.str("content"), it.str("status", "pending"))
                },
                schedule = raw.obj("schedule")?.let { ScheduleRecord.fromJson(it) },
                occurrenceAt = raw.get("occurrence_at")?.takeIf { !it.isJsonNull }?.let {
                    runCatching { it.asLong }.getOrNull()
                },
                taskId = raw.intOrNull("task_id"),
                taskReport = raw.obj("task_report")?.let { TaskReportCard.fromJson(it) },
                files = raw.arr("files").objects().mapNotNull { presentedFileFrom(it) },
                summary = raw.str("summary"),
                agent = raw.obj("agent"),
                message = raw.str("message"),
                turn = raw.intOrNull("turn"),
                snapshot = if (type == "live-snapshot") raw else null,
                raw = raw,
            )
        }
    }
}

data class HistoryPayload(
    val messages: List<JsonObject>,
    val schedules: List<ScheduleRecord>,
    val hasMore: Boolean,
    val beforeSeq: Int?,
    val raw: JsonObject = JsonObject(),
) {
    companion object {
        fun fromJson(o: JsonObject): HistoryPayload = HistoryPayload(
            messages = o.arr("messages").objects(),
            schedules = o.arr("schedules").objects().map { ScheduleRecord.fromJson(it) },
            hasMore = o.bool("hasMore"),
            beforeSeq = o.intOrNull("beforeSeq"),
            raw = o,
        )
    }
}

data class TaskPreviewTurnPayload(
    val seq: Int,
    val thinking: String = "",
    val tools: List<JsonObject> = emptyList(),
    val raw: JsonObject = JsonObject(),
)

data class TaskPreviewPayload(
    val taskId: Int,
    val taskText: String,
    val status: String,
    val createdAt: String,
    val updatedAt: String,
    val subAgentName: String,
    val classId: Int,
    val className: String,
    val classDescription: String,
    val skills: List<com.xgrass.chat.domain.ComposerSkill> = emptyList(),
    val messages: List<JsonObject>,
    val summary: String?,
    val summaryTitle: String?,
    val summaryFiles: List<PresentedFile>,
    val pendingQuestion: QuestionAsk?,
    val summaryCitations: List<Citation> = emptyList(),
    val title: String = "",
    /** Plan mode stored on the node; null when the payload carries no `mode`. */
    val planMode: Boolean? = null,
) {
    companion object {
        fun fromJson(o: JsonObject): TaskPreviewPayload {
            val task = o.obj("task") ?: JsonObject()
            val subAgent = o.obj("subAgent") ?: JsonObject()
            val clazz = o.obj("class") ?: JsonObject()
            val summaryObj = o.obj("summary")
            val pending = o.obj("pendingQuestion")
            return TaskPreviewPayload(
                taskId = task.int("id"),
                taskText = task.str("task"),
                status = task.str("status"),
                createdAt = task.str("createdAt"),
                updatedAt = task.str("updatedAt"),
                subAgentName = subAgent.str("name"),
                classId = task.int("classId"),
                className = clazz.str("name"),
                classDescription = clazz.str("description"),
                skills = clazz.arr("skills").objects().map {
                    com.xgrass.chat.domain.ComposerSkill(
                        name = it.str("name"),
                        description = it.str("description"),
                        disableModelInvocation = it.bool("disableModelInvocation"),
                    )
                },
                messages = o.arr("messages").objects(),
                summary = summaryObj?.strOrNull("summary"),
                summaryTitle = summaryObj?.strOrNull("title"),
                summaryFiles = summaryObj?.arr("files")?.objects()?.mapNotNull {
                    presentedFileFrom(it)
                } ?: emptyList(),
                pendingQuestion = pending?.let {
                    QuestionAsk(
                        it.str("requestId"),
                        it.arr("questions").objects().map { q -> QuestionSpec.fromJson(q) },
                    )
                },
                summaryCitations = summaryObj?.let { parseCitations(it.arr("citations")) } ?: emptyList(),
                title = task.str("title"),
                planMode = o.obj("mode")?.bool("active"),
            )
        }
    }
}

data class ReasoningEffortView(val id: String, val name: String, val wire: String? = null)

data class ModelReasoning(
    val efforts: List<ReasoningEffortView> = emptyList(),
    val defaultEffort: String? = null,
)

data class ProviderModel(
    val id: String,
    val name: String = "",
    val contextWindow: Int? = null,
    val detectedContextWindow: Int? = null,
    val reasoningEfforts: JsonElement? = null,
) {
    fun toJson(): JsonObject = JsonObject().also { o ->
        o.addProperty("id", id)
        if (name.isNotEmpty() && name != id) o.addProperty("name", name)
        contextWindow?.let { o.addProperty("contextWindow", it) }
        reasoningEfforts?.let { o.add("reasoningEfforts", it) }
    }

    companion object {
        fun fromJson(o: JsonObject) = ProviderModel(
            id = o.str("id"),
            name = o.str("name", o.str("id")),
            contextWindow = o.intOrNull("contextWindow"),
            detectedContextWindow = o.intOrNull("detectedContextWindow"),
            reasoningEfforts = o.get("reasoningEfforts")?.takeIf { !it.isJsonNull },
        )
    }
}

data class ProviderView(
    val id: String,
    val displayName: String,
    val baseUrl: String = "",
    val models: List<ProviderModel> = emptyList(),
    val source: String = "custom",
    val hasApiKey: Boolean = false,
    val ready: Boolean = false,
    val env: List<String> = emptyList(),
    val baseUrlEnv: List<String> = emptyList(),
    val retryMode: String? = null,
) {
    companion object {
        fun fromJson(o: JsonObject) = ProviderView(
            id = o.str("id"),
            displayName = o.str("displayName", o.str("id")),
            baseUrl = o.str("baseUrl"),
            models = o.arr("models").objects().map { ProviderModel.fromJson(it) },
            source = o.str("source", "custom"),
            hasApiKey = o.bool("hasApiKey"),
            ready = o.bool("ready"),
            env = o.strList("env"),
            baseUrlEnv = o.strList("baseUrlEnv"),
            retryMode = o.strOrNull("retryMode"),
        )
    }
}

data class ProvidersPayload(
    val providers: List<ProviderView>,
    val activeProvider: String?,
    val activeModel: String?,
    val workerModels: JsonArray,
    val thinking: String,
    val reasoning: ModelReasoning?,
    val raw: JsonObject = JsonObject(),
) {
    companion object {
        fun fromJson(o: JsonObject): ProvidersPayload {
            val reasoningObj = o.obj("reasoning")
            return ProvidersPayload(
                providers = o.arr("providers").objects().map { ProviderView.fromJson(it) },
                activeProvider = o.strOrNull("activeProvider"),
                activeModel = o.strOrNull("activeModel"),
                workerModels = o.arr("workerModels"),
                thinking = o.str("thinking"),
                reasoning = reasoningObj?.let {
                    ModelReasoning(
                        efforts = it.arr("efforts").objects().map { e ->
                            ReasoningEffortView(e.str("id"), e.str("name", e.str("id")), e.strOrNull("wire"))
                        },
                        defaultEffort = it.strOrNull("defaultEffort"),
                    )
                },
                raw = o,
            )
        }
    }
}

data class WorkspaceEntry(val path: String, val kind: String = "file")

data class LanCandidate(
    val harnessId: String,
    val name: String,
    val version: String = "",
    val origin: String,
    val host: String = "",
    val port: Int = 0,
    val discoveredAt: Long = System.currentTimeMillis(),
)

data class NodeConnection(
    val harnessId: String,
    val label: String,
    val origin: String,
    val token: String,
    val source: String,
    val protocolVersion: Int = 1,
    val capabilities: Map<String, Boolean> = emptyMap(),
    val trustedCertPem: String? = null,
) {
    override fun toString(): String = "NodeConnection(harnessId=$harnessId, origin=$origin, source=$source)"
}

enum class ThemeMode(val wire: String) { System("system"), Light("light"), Dark("dark") }

enum class PaletteId(val wire: String, val labelZh: String) {
    Neutral("neutral", "中性"),
    Warm("warm", "暖纸"),
    Forest("forest", "森绿"),
    Ocean("ocean", "海青"),
    Dusk("dusk", "暮色"),
    Graphite("graphite", "石墨");

    companion object {
        /** Unknown or missing wire ids fall back to Neutral. */
        fun fromWire(value: String?): PaletteId = entries.firstOrNull { it.wire == value } ?: Neutral
    }
}

object AppearanceDefaults {
    const val THEME = "dark"
    const val PALETTE = "neutral"
    const val LOCALE = "zh"
    const val FONT_SIZE = 13
    const val CHAT_FONT_SIZE = 16
    val CHAT_FONT_SIZES = listOf(12, 13, 14, 15, 16, 18)
    fun normalizeChatFontSize(value: Int?): Int = value?.takeIf { it in CHAT_FONT_SIZES } ?: CHAT_FONT_SIZE
    const val BUSY_SEND = "queue"
    const val AFTER_DISPATCH = "continue"
    const val MULTI_TASK = "parallel"
    const val ON_CRASH_TASKS = "stop"
    const val ON_INTERRUPT = "stop"
    const val IMAGE_READ = "tool"
    const val TRANSCRIPT_VIEW = "compact"
    const val COLLAPSE_TIMING = "completion"
    const val FOLDED_REPLIES = "final"
}
