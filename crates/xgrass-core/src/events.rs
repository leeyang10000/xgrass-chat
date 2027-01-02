//! The single wire shape both shells emit. Tauri forwards each value as a
//! `chat-event` payload; Axum forwards the same JSON over SSE.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::broadcast;

/// One attachment chip on a live user message (same shape as history).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserAttachment {
    pub name: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

/// One selectable answer on a [`QuestionSpec`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// One question the model asks the user. Mirrors the harness `questions[]`
/// argument of `ask_user_question`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestionSpec {
    #[serde(default)]
    pub id: String,
    pub question: String,
    #[serde(default)]
    pub header: String,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    #[serde(default, alias = "multiSelect")]
    pub multi_select: bool,
}

/// One answered question travelling back from the composer card.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QuestionAnswer {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub selected: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ChatEvent {
    ThinkingStart,
    ThinkingDelta {
        delta: String,
    },
    ThinkingEnd,
    TextDelta {
        delta: String,
    },
    ToolStart {
        tool_call_id: String,
        tool_name: String,
        args: Value,
    },
    ToolUpdate {
        tool_call_id: String,
        tool_name: String,
        args: Value,
        text: String,
    },
    ToolCallDelta {
        tool_call_id: String,
        tool_name: String,
        delta: String,
    },
    ToolEnd {
        tool_call_id: String,
        tool_name: String,
        content: String,
        is_error: bool,
        details: Option<Value>,
    },
    /// Optional context/usage note; accepted by the UI but not required.
    ///
    /// `input_tokens` is the uncached prompt remainder: locally estimated when
    /// the provider reports nothing, otherwise taken from the provider's
    /// disjoint bucket. `cache_read_tokens`/`cache_write_tokens` come from the
    /// provider and are omitted when zero. `first_token_ms` measures this LLM
    /// call's TurnStart up to its first non-empty thinking/text/tool-call
    /// delta; `decode_ms` measures that first token to the last delta (not to
    /// `Done`, which can wait on the usage trailer). Both are absent when the
    /// call produced no text.
    Context {
        #[serde(skip_serializing_if = "Option::is_none")]
        input_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        cache_read_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        cache_write_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        total_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        output_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        provider: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        first_token_ms: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        decode_ms: Option<u64>,
        /// Wall time of this model call, for the session activity panel.
        #[serde(skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
        /// The route's maximum context, so the footer can show occupancy.
        #[serde(skip_serializing_if = "Option::is_none")]
        context_window: Option<u64>,
        /// Billed prompt size of this call: uncached + cache read + cache write.
        #[serde(skip_serializing_if = "Option::is_none")]
        pressure_tokens: Option<u64>,
        /// Heuristic composition of the last request, for the occupancy panel.
        #[serde(skip_serializing_if = "Option::is_none")]
        system_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        tools_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        message_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        skills_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        mcp_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        subagent_tokens: Option<u64>,
    },
    /// A real, model-facing context injection. `producer` names the source
    /// (for example `time-context`), `form` tells the UI how to render the
    /// body, and `text` is the injected text itself. This is deliberately
    /// separate from [`ChatEvent::Context`], which carries usage numbers.
    ContextInject {
        producer: String,
        label: String,
        form: String,
        text: String,
    },
    /// A tool wants to leave the current sandbox policy for one call. The UI
    /// shows this as a composer overlay and answers with
    /// [`ChatService::answer_approval`](crate::agent::ChatService::answer_approval).
    ApprovalAsk {
        request_id: String,
        tool_name: String,
        permissions: String,
        justification: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        command: Option<String>,
        /// Whether the UI may offer "Always allow" (desktop apps and browser
        /// origins). Sandbox escalations stay one-shot.
        rememberable: bool,
        /// Worker task that owns this prompt; omitted for the lead chat.
        #[serde(default, rename = "taskId", skip_serializing_if = "Option::is_none")]
        task_id: Option<i64>,
    },
    /// A pending approval was cancelled without a user answer (for example the
    /// task was interrupted). The composer drops the overlay for this request.
    ApprovalDismiss {
        request_id: String,
    },
    /// The `ask_user_question` tool wants the user to pick or type an answer.
    /// The composer shows a question card and replies with
    /// [`ChatService::answer_question`](crate::agent::ChatService::answer_question).
    QuestionAsk {
        request_id: String,
        questions: Vec<QuestionSpec>,
    },
    PlanReviewAsk {
        request_id: String,
        plan: String,
        title: String,
        /// Workspace `.md` file the tool wrote under `.xgrass-chat/plans/`.
        #[serde(skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        /// The worker task that submitted this plan; omitted for the lead.
        #[serde(default, rename = "taskId", skip_serializing_if = "Option::is_none")]
        task_id: Option<i64>,
        /// The worker instance that submitted this plan; omitted for the lead.
        #[serde(
            default,
            rename = "subAgentId",
            skip_serializing_if = "Option::is_none"
        )]
        sub_agent_id: Option<i64>,
    },
    Mode {
        active: bool,
        pending: bool,
    },
    Todo {
        todos: Value,
    },
    Job {
        job: Value,
    },
    Terminal {
        session_id: String,
        event: String,
        data: Value,
    },
    Subagent {
        agent: Value,
    },
    SubagentSettled {
        agent: Value,
    },
    /// A worker published its task report. The lead chat only flips the task
    /// card; an open TaskPreview appends the report. Never wakes the lead.
    SubagentSummary {
        agent: Value,
    },
    /// A completed worker's report belongs in the lead transcript: the summary
    /// markdown is the reply and `files` are that turn's presented deliverables.
    /// `task_report` is the full completion card (task info, status, title and
    /// summary), so the UI can open TaskPreview from it.
    /// Emitted without waking the lead.
    SubagentReport {
        summary: String,
        files: Value,
        task_id: i64,
        task_report: Value,
        /// Merged `workspace/changes` summary across the child's turns; `null`
        /// when the worker changed no files.
        workspace_changes: Value,
        /// Aggregated child token usage, with the same snake_case buckets as
        /// [`ChatEvent::Context`].
        usage: Value,
        /// Wall-clock duration from task creation to settlement.
        duration_ms: u64,
    },
    McpToolsLoaded {
        server: String,
        tools: Vec<String>,
    },
    /// The user or a worker asked to show an app UI. `app` is one
    /// `AppOpenRecord` (summary + the gateway URL the iframe may load).
    /// `source` is `"worker"` for worker-initiated opens; older events omit it
    /// and keep the ordinary Launchpad/AppMessageCard behavior.
    AppOpen {
        app: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
    },
    /// Catalog refresh for the Launchpad: `apps` is an array of `AppSummary`.
    AppList {
        apps: Value,
    },
    /// One app-to-lead message, already attached to the assistant row as an
    /// `appMessages` record; `message` is one `AppMessageRecord`.
    AppMessage {
        message: Value,
    },
    /// An app's install/run status changed; `app` is one `AppSummary`.
    AppStateChanged {
        app: Value,
    },
    /// One public worker tool activity update forwarded from the app activity
    /// stream for host-side lightweight feedback. Never carries secrets.
    AppActivity {
        app_key: String,
        event: xgrass_app::AppActivityEvent,
    },
    /// A direct user prompt claimed by a turn. Broadcast before `turn-start`
    /// so other connected clients can render the user bubble.
    User {
        id: String,
        text: String,
        #[serde(default)]
        attachments: Vec<UserAttachment>,
        #[serde(default)]
        plan: bool,
    },
    TurnStart {
        turn: u64,
    },
    /// A failed model step is about to be replayed.
    Retry {
        turn: u64,
        step: u64,
        attempt: usize,
        max_attempts: usize,
        phase: String,
        reason: String,
    },
    /// One model call started inside a turn. The footer counts steps from it
    /// and reveals its readings once the first step exists.
    StepStart {
        turn: u64,
        step: u64,
    },
    /// One compaction pass started; the process row shows a live bar.
    CompactionStart {
        turn: u64,
        step: u64,
    },
    /// One compaction pass settled. `shadowed` is the number of surface
    /// messages replaced by the checkpoint (0 when pruning alone sufficed).
    CompactionEnd {
        turn: u64,
        step: u64,
        shadowed: usize,
        summary: String,
    },
    /// One background compaction job changed state (`queued`, `running`,
    /// `ready`, `applied`, `no-history`, `superseded`, `failed`, `cancelled`).
    /// The payload carries id, source, trigger, covered counts and failure.
    CompactionJob {
        job: Value,
    },
    TurnEnd {
        turn: u64,
        duration_ms: u64,
    },
    ScheduleCreated {
        schedule: Value,
    },
    /// A schedule was edited, paused, resumed, run now, deleted
    /// (`{ "id", "deleted": true }`) or cleared in bulk.
    ScheduleChanged {
        schedule: Value,
    },
    ScheduleTrigger {
        schedule: Value,
        occurrence_at: i64,
    },
    /// Host started system playback of a synthesized clip. Desktop plays
    /// through the OS output device; phone clients GET `/api/tts/clips/{id}`.
    TtsPlay {
        id: String,
        voice: String,
        duration_ms: u64,
    },
    /// Prefill the lead composer without sending a turn. Used by the
    /// Schedules app “create in a session” / recommendation actions.
    ComposerDraft {
        text: String,
    },
    Done {
        #[serde(skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
        /// Run totals, summed from the per-call `Context` notes. The UI uses
        /// these only when those notes were dropped (for example a lagged
        /// subscriber), so a settled turn can still show its usage chip.
        /// `input_tokens` is the uncached prompt remainder; cache buckets are
        /// the provider-reported ones and are omitted when zero.
        #[serde(skip_serializing_if = "Option::is_none")]
        input_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        cache_read_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        cache_write_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        total_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        output_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        provider: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        first_token_ms: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        decode_ms: Option<u64>,
        /// The route's maximum context, so a refresh or a dropped `context`
        /// note still shows occupancy.
        #[serde(skip_serializing_if = "Option::is_none")]
        context_window: Option<u64>,
        /// Billed prompt size of the last call, paired with `context_window`.
        #[serde(skip_serializing_if = "Option::is_none")]
        pressure_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        system_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        tools_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        message_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        skills_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        mcp_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        subagent_tokens: Option<u64>,
    },
    Error {
        message: String,
        /// Session log path when the failure came from session storage, so the
        /// user can find the artifact instead of guessing.
        #[serde(skip_serializing_if = "Option::is_none")]
        log_path: Option<String>,
    },
}

/// One live tool invocation mirrored for late-joining clients.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveTool {
    pub tool_call_id: String,
    pub tool_name: String,
    #[serde(default)]
    pub args: Value,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub is_error: bool,
    pub running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

/// Complete payload of a pending approval overlay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveApprovalAsk {
    pub request_id: String,
    pub tool_name: String,
    pub permissions: String,
    pub justification: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default)]
    pub rememberable: bool,
    #[serde(default, rename = "taskId", skip_serializing_if = "Option::is_none")]
    pub task_id: Option<i64>,
}

/// Complete payload of a pending question overlay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveQuestionAsk {
    pub request_id: String,
    pub questions: Vec<QuestionSpec>,
}

/// Complete payload of a pending plan-review overlay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LivePlanReviewAsk {
    pub request_id: String,
    pub plan: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, rename = "taskId", skip_serializing_if = "Option::is_none")]
    pub task_id: Option<i64>,
    #[serde(
        default,
        rename = "subAgentId",
        skip_serializing_if = "Option::is_none"
    )]
    pub sub_agent_id: Option<i64>,
}

/// Snapshot of the in-flight turn sent once as the first SSE frame.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveSnapshot {
    pub busy: bool,
    pub turn: Option<u64>,
    pub thinking: String,
    pub text: String,
    pub tools: Vec<LiveTool>,
    pub approvals: Vec<LiveApprovalAsk>,
    pub questions: Vec<LiveQuestionAsk>,
    pub plan_reviews: Vec<LivePlanReviewAsk>,
    pub compaction: bool,
    /// Latest state per background compaction job (deduped by id), so a
    /// reconnecting client restores progress without replaying old events.
    #[serde(default)]
    pub compaction_jobs: Vec<Value>,
}

impl LiveSnapshot {
    /// Wire frame for the first SSE message: `{ "type": "live-snapshot", ... }`.
    pub fn to_json(&self) -> String {
        let mut value =
            serde_json::to_value(self).unwrap_or_else(|_| Value::Object(Default::default()));
        if let Some(object) = value.as_object_mut() {
            object.insert("type".into(), Value::String("live-snapshot".into()));
        }
        value.to_string()
    }
}

#[derive(Default)]
struct LiveMirrorState {
    busy: bool,
    turn: Option<u64>,
    thinking: String,
    text: String,
    tools: Vec<LiveTool>,
    approvals: Vec<LiveApprovalAsk>,
    questions: Vec<LiveQuestionAsk>,
    plan_reviews: Vec<LivePlanReviewAsk>,
    compaction: bool,
    compaction_jobs: Vec<Value>,
}

impl LiveMirrorState {
    fn clear(&mut self) {
        self.busy = false;
        self.turn = None;
        self.thinking.clear();
        self.text.clear();
        self.tools.clear();
        self.approvals.clear();
        self.questions.clear();
        self.plan_reviews.clear();
        self.compaction = false;
        // Compaction jobs are independent of the chat turn; stopping a turn
        // does not cancel them. Keep the bounded job snapshot for reconnects.
    }

    fn snapshot(&self) -> LiveSnapshot {
        LiveSnapshot {
            busy: self.busy,
            turn: self.turn,
            thinking: self.thinking.clone(),
            text: self.text.clone(),
            tools: self.tools.clone(),
            approvals: self.approvals.clone(),
            questions: self.questions.clone(),
            plan_reviews: self.plan_reviews.clone(),
            compaction: self.compaction,
            compaction_jobs: self.compaction_jobs.clone(),
        }
    }

    fn apply(&mut self, event: &ChatEvent) {
        match event {
            ChatEvent::User { .. } => {}
            ChatEvent::TurnStart { turn } => {
                self.busy = true;
                self.turn = Some(*turn);
                self.thinking.clear();
                self.text.clear();
                self.tools.clear();
                self.approvals.clear();
                self.questions.clear();
                self.plan_reviews.clear();
                self.compaction = false;
            }
            ChatEvent::Retry { turn, .. } | ChatEvent::StepStart { turn, .. } => {
                self.busy = true;
                self.turn = Some(*turn);
            }
            ChatEvent::ThinkingStart => {}
            ChatEvent::ThinkingDelta { delta } => self.thinking.push_str(delta),
            ChatEvent::ThinkingEnd => {}
            ChatEvent::TextDelta { delta } => self.text.push_str(delta),
            ChatEvent::ToolStart {
                tool_call_id,
                tool_name,
                args,
            } => {
                if let Some(tool) = self
                    .tools
                    .iter_mut()
                    .find(|t| &t.tool_call_id == tool_call_id)
                {
                    tool.tool_name = tool_name.clone();
                    tool.args = args.clone();
                    tool.running = true;
                } else {
                    self.tools.push(LiveTool {
                        tool_call_id: tool_call_id.clone(),
                        tool_name: tool_name.clone(),
                        args: args.clone(),
                        content: String::new(),
                        is_error: false,
                        running: true,
                        details: None,
                    });
                }
            }
            ChatEvent::ToolUpdate {
                tool_call_id,
                tool_name,
                args,
                text,
            } => {
                if let Some(tool) = self
                    .tools
                    .iter_mut()
                    .find(|t| &t.tool_call_id == tool_call_id)
                {
                    tool.tool_name = tool_name.clone();
                    if !args.is_null() {
                        tool.args = args.clone();
                    }
                    if !text.is_empty() {
                        tool.content = text.clone();
                    }
                }
            }
            ChatEvent::ToolCallDelta {
                tool_call_id,
                tool_name,
                delta,
            } => {
                // Argument streaming is not rendered as its own row; keep an
                // existing mirrored entry's name fresh if one was opened.
                if let Some(tool) = self
                    .tools
                    .iter_mut()
                    .find(|t| &t.tool_call_id == tool_call_id)
                {
                    if tool.tool_name.is_empty() {
                        tool.tool_name = tool_name.clone();
                    }
                    if tool.content.is_empty() {
                        tool.content = delta.clone();
                    }
                }
            }
            ChatEvent::ToolEnd {
                tool_call_id,
                tool_name,
                content,
                is_error,
                details,
            } => {
                if let Some(tool) = self
                    .tools
                    .iter_mut()
                    .find(|t| &t.tool_call_id == tool_call_id)
                {
                    tool.tool_name = tool_name.clone();
                    tool.content = content.clone();
                    tool.is_error = *is_error;
                    tool.running = false;
                    tool.details = details.clone();
                } else {
                    self.tools.push(LiveTool {
                        tool_call_id: tool_call_id.clone(),
                        tool_name: tool_name.clone(),
                        args: Value::Object(Default::default()),
                        content: content.clone(),
                        is_error: *is_error,
                        running: false,
                        details: details.clone(),
                    });
                }
            }
            ChatEvent::ApprovalAsk {
                request_id,
                tool_name,
                permissions,
                justification,
                command,
                rememberable,
                task_id,
            } => {
                let ask = LiveApprovalAsk {
                    request_id: request_id.clone(),
                    tool_name: tool_name.clone(),
                    permissions: permissions.clone(),
                    justification: justification.clone(),
                    command: command.clone(),
                    rememberable: *rememberable,
                    task_id: *task_id,
                };
                if let Some(existing) = self
                    .approvals
                    .iter_mut()
                    .find(|item| item.request_id == *request_id)
                {
                    *existing = ask;
                } else {
                    self.approvals.push(ask);
                }
            }
            ChatEvent::ApprovalDismiss { request_id } => {
                self.approvals.retain(|item| item.request_id != *request_id);
            }
            ChatEvent::QuestionAsk {
                request_id,
                questions,
            } => {
                let ask = LiveQuestionAsk {
                    request_id: request_id.clone(),
                    questions: questions.clone(),
                };
                if let Some(existing) = self
                    .questions
                    .iter_mut()
                    .find(|item| item.request_id == *request_id)
                {
                    *existing = ask;
                } else {
                    self.questions.push(ask);
                }
            }
            ChatEvent::PlanReviewAsk {
                request_id,
                plan,
                title,
                path,
                task_id,
                sub_agent_id,
            } => {
                let ask = LivePlanReviewAsk {
                    request_id: request_id.clone(),
                    plan: plan.clone(),
                    title: title.clone(),
                    path: path.clone(),
                    task_id: *task_id,
                    sub_agent_id: *sub_agent_id,
                };
                if let Some(existing) = self
                    .plan_reviews
                    .iter_mut()
                    .find(|item| item.request_id == *request_id)
                {
                    *existing = ask;
                } else {
                    self.plan_reviews.push(ask);
                }
            }
            ChatEvent::CompactionStart { .. } => self.compaction = true,
            ChatEvent::CompactionEnd { .. } => self.compaction = false,
            ChatEvent::CompactionJob { job } => {
                if let Some(id) = job.get("id").and_then(Value::as_str) {
                    if let Some(existing) = self
                        .compaction_jobs
                        .iter_mut()
                        .find(|item| item.get("id").and_then(Value::as_str) == Some(id))
                    {
                        *existing = job.clone();
                    } else {
                        self.compaction_jobs.push(job.clone());
                        if self.compaction_jobs.len() > 20 {
                            let overflow = self.compaction_jobs.len() - 20;
                            self.compaction_jobs.drain(..overflow);
                        }
                    }
                }
            }
            ChatEvent::Done { .. } => self.clear(),
            ChatEvent::Error { .. } => {}
            _ => {}
        }
    }
}

/// Broadcast sender shared by every host event producer. Every `send` updates
/// the live turn mirror under the same lock that `subscribe_with_snapshot`
/// uses, so a late subscriber gets an atomic snapshot + subsequent stream.
#[derive(Clone)]
pub struct ChatEventBus {
    sender: broadcast::Sender<ChatEvent>,
    live: std::sync::Arc<std::sync::Mutex<LiveMirrorState>>,
}

impl ChatEventBus {
    pub fn new(sender: broadcast::Sender<ChatEvent>) -> Self {
        Self {
            sender,
            live: std::sync::Arc::new(std::sync::Mutex::new(LiveMirrorState::default())),
        }
    }

    /// Create a paired bus and receiver (for tests and standalone hosts).
    pub fn channel(capacity: usize) -> (Self, broadcast::Receiver<ChatEvent>) {
        let (sender, receiver) = broadcast::channel(capacity);
        (Self::new(sender), receiver)
    }

    pub fn raw_sender(&self) -> broadcast::Sender<ChatEvent> {
        self.sender.clone()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ChatEvent> {
        self.sender.subscribe()
    }

    /// Subscribe and clone the live snapshot atomically: no event can fall
    /// between the snapshot and the receiver, and none is duplicated.
    pub fn subscribe_with_snapshot(&self) -> (broadcast::Receiver<ChatEvent>, LiveSnapshot) {
        let live = self.live.lock().expect("chat event live mirror lock");
        let receiver = self.sender.subscribe();
        let snapshot = live.snapshot();
        (receiver, snapshot)
    }

    pub fn snapshot(&self) -> LiveSnapshot {
        self.live
            .lock()
            .expect("chat event live mirror lock")
            .snapshot()
    }

    pub fn send(&self, event: ChatEvent) -> Result<usize, broadcast::error::SendError<ChatEvent>> {
        let mut live = self.live.lock().expect("chat event live mirror lock");
        live.apply(&event);
        let result = self.sender.send(event);
        drop(live);
        result
    }

    /// A pending approval was answered locally; drop it from the mirror
    /// without emitting another broadcast frame.
    pub fn remove_approval(&self, request_id: &str) {
        self.live
            .lock()
            .expect("chat event live mirror lock")
            .approvals
            .retain(|item| item.request_id != request_id);
    }

    pub fn remove_question(&self, request_id: &str) {
        self.live
            .lock()
            .expect("chat event live mirror lock")
            .questions
            .retain(|item| item.request_id != request_id);
    }

    pub fn remove_plan_review(&self, request_id: &str) {
        self.live
            .lock()
            .expect("chat event live mirror lock")
            .plan_reviews
            .retain(|item| item.request_id != request_id);
    }

    /// Abort / Done housekeeping: clear live text and pending overlays.
    pub fn clear_live(&self) {
        self.live
            .lock()
            .expect("chat event live mirror lock")
            .clear();
    }
}

impl From<broadcast::Sender<ChatEvent>> for ChatEventBus {
    fn from(sender: broadcast::Sender<ChatEvent>) -> Self {
        Self::new(sender)
    }
}

impl ChatEvent {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| {
            "{\"type\":\"error\",\"message\":\"event serialization failed\"}".to_string()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use xgrass_app::{AppChannel, AppKey, AppMessageRecord, AppOpenRecord, AppStatus, AppSummary};

    fn app_summary() -> AppSummary {
        AppSummary {
            key: "dev:7:demo".into(),
            id: "demo".into(),
            name: "Demo".into(),
            version: "0.1.0".into(),
            description: "fixture".into(),
            i18n: Default::default(),
            icon: Some("🧪".into()),
            logo: None,
            category: Some("tools".into()),
            channel: AppChannel::Dev,
            task_id: Some(7),
            status: AppStatus::Running,
            error: None,
            diagnostics: vec!["inferred".into()],
            ui_type: "static".into(),
            services: vec!["web".into()],
            mcp_servers: vec!["tools".into()],
            skills: vec!["skills/helper/SKILL.md".into()],
            path: "tasks/7/apps/demo".into(),
            builtin: false,
            multi_instance: true,
            xgrass_chat_version_requirement: None,
            platforms: Vec::new(),
            hardware: None,
        }
    }

    #[test]
    fn app_events_use_kebab_case_tags_and_round_trip_snake_case_fields() {
        let summary = app_summary();
        let open = ChatEvent::AppOpen {
            app: serde_json::to_value(AppOpenRecord {
                app: summary.clone(),
                url: "http://127.0.0.1:4567/apps/dev/7/demo/ui/ui/index.html".into(),
            })
            .unwrap(),
            source: None,
        };
        let value: Value = serde_json::from_str(&open.to_json()).unwrap();
        assert_eq!(value["type"], "app-open");
        assert!(value.get("source").is_none());
        assert_eq!(
            value["app"]["url"],
            "http://127.0.0.1:4567/apps/dev/7/demo/ui/ui/index.html"
        );
        assert_eq!(value["app"]["app"]["key"], "dev:7:demo");
        assert_eq!(value["app"]["app"]["taskId"], 7);
        assert_eq!(value["app"]["app"]["channel"], "dev");
        assert_eq!(value["app"]["app"]["uiType"], "static");
        assert_eq!(value["app"]["app"]["mcpServers"][0], "tools");
        let round: ChatEvent = serde_json::from_str(&open.to_json()).unwrap();
        assert!(matches!(round, ChatEvent::AppOpen { source: None, .. }));

        let worker_open = ChatEvent::AppOpen {
            app: serde_json::to_value(AppOpenRecord {
                app: summary.clone(),
                url: "http://127.0.0.1:4567/apps/dev/7/demo/ui/ui/index.html".into(),
            })
            .unwrap(),
            source: Some("worker".into()),
        };
        let worker_value: Value = serde_json::from_str(&worker_open.to_json()).unwrap();
        assert_eq!(worker_value["source"], "worker");
        let round: ChatEvent = serde_json::from_str(&worker_open.to_json()).unwrap();
        assert!(matches!(
            round,
            ChatEvent::AppOpen {
                source: Some(ref source),
                ..
            } if source == "worker"
        ));

        let list = ChatEvent::AppList {
            apps: serde_json::to_value(vec![summary.clone()]).unwrap(),
        };
        let value: Value = serde_json::from_str(&list.to_json()).unwrap();
        assert_eq!(value["type"], "app-list");
        assert_eq!(value["apps"][0]["key"], "dev:7:demo");

        let record = AppMessageRecord {
            id: "m1".into(),
            app_key: "dev:7:demo".into(),
            app_id: "demo".into(),
            app_name: "Demo".into(),
            app_icon: None,
            app_channel: AppChannel::Dev,
            app_task_id: Some(7),
            text: "hello".into(),
            markdown: Some("**hello**".into()),
            metadata: Some(json!({ "job": 3 })),
            timestamp: 42,
        };
        let message = ChatEvent::AppMessage {
            message: serde_json::to_value(&record).unwrap(),
        };
        let value: Value = serde_json::from_str(&message.to_json()).unwrap();
        assert_eq!(value["type"], "app-message");
        assert_eq!(value["message"]["appKey"], "dev:7:demo");
        assert_eq!(value["message"]["text"], "hello");
        let round: ChatEvent = serde_json::from_str(&message.to_json()).unwrap();
        let ChatEvent::AppMessage { message: round } = round else {
            panic!("expected app-message");
        };
        let record_back: AppMessageRecord = serde_json::from_value(round).unwrap();
        assert_eq!(record_back, record);

        let changed = ChatEvent::AppStateChanged {
            app: serde_json::to_value(&summary).unwrap(),
        };
        let value: Value = serde_json::from_str(&changed.to_json()).unwrap();
        assert_eq!(value["type"], "app-state-changed");
        assert_eq!(value["app"]["status"], "running");

        // App keys are frozen stable strings.
        assert_eq!(
            AppKey::parse("release:demo").unwrap().as_string(),
            "release:demo"
        );
        assert_eq!(
            AppKey::parse("dev:7:demo").unwrap().as_string(),
            "dev:7:demo"
        );
        assert!(AppKey::parse("dev:x:demo").is_err());
    }

    #[test]
    fn existing_events_keep_their_wire_shape() {
        let event = ChatEvent::TextDelta { delta: "hi".into() };
        let value: Value = serde_json::from_str(&event.to_json()).unwrap();
        assert_eq!(value["type"], "text-delta");
        assert_eq!(value["delta"], "hi");
        let event = ChatEvent::McpToolsLoaded {
            server: "docs".into(),
            tools: vec!["search".into()],
        };
        let value: Value = serde_json::from_str(&event.to_json()).unwrap();
        assert_eq!(value["type"], "mcp-tools-loaded");
        assert_eq!(value["server"], "docs");
        let event = ChatEvent::ComposerDraft {
            text: "请根据需求创建一个自动化任务。".into(),
        };
        let value: Value = serde_json::from_str(&event.to_json()).unwrap();
        assert_eq!(value["type"], "composer-draft");
        assert_eq!(value["text"], "请根据需求创建一个自动化任务。");
        let round: ChatEvent = serde_json::from_str(&event.to_json()).unwrap();
        assert!(matches!(
            round,
            ChatEvent::ComposerDraft { ref text } if text == "请根据需求创建一个自动化任务。"
        ));
    }

    #[test]
    fn user_event_carries_id_text_attachments_and_plan() {
        let event = ChatEvent::User {
            id: "m1".into(),
            text: "hello".into(),
            attachments: vec![UserAttachment {
                name: "a.txt".into(),
                path: "/tmp/a.txt".into(),
                size: Some(3),
            }],
            plan: true,
        };
        let value: Value = serde_json::from_str(&event.to_json()).unwrap();
        assert_eq!(value["type"], "user");
        assert_eq!(value["id"], "m1");
        assert_eq!(value["text"], "hello");
        assert_eq!(value["attachments"][0]["name"], "a.txt");
        assert_eq!(value["plan"], true);
    }

    #[tokio::test]
    async fn two_subscribers_both_receive_the_same_text_delta() {
        let (bus, mut first) = ChatEventBus::channel(16);
        let mut second = bus.subscribe();
        bus.send(ChatEvent::TextDelta {
            delta: "shared".into(),
        })
        .unwrap();
        for receiver in [&mut first, &mut second] {
            match receiver.recv().await.unwrap() {
                ChatEvent::TextDelta { delta } => assert_eq!(delta, "shared"),
                other => panic!("expected text-delta, got {other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn late_subscriber_gets_snapshot_and_only_later_deltas() {
        let (bus, _ignored) = ChatEventBus::channel(16);
        bus.send(ChatEvent::TurnStart { turn: 7 }).unwrap();
        bus.send(ChatEvent::ThinkingDelta {
            delta: "think ".into(),
        })
        .unwrap();
        bus.send(ChatEvent::TextDelta {
            delta: "hel".into(),
        })
        .unwrap();
        bus.send(ChatEvent::TextDelta { delta: "lo".into() })
            .unwrap();
        let (mut late, snapshot) = bus.subscribe_with_snapshot();
        assert!(snapshot.busy);
        assert_eq!(snapshot.turn, Some(7));
        assert_eq!(snapshot.thinking, "think ");
        assert_eq!(snapshot.text, "hello");
        let wire: Value = serde_json::from_str(&snapshot.to_json()).unwrap();
        assert_eq!(wire["type"], "live-snapshot");
        assert_eq!(wire["text"], "hello");

        // Only the post-subscribe delta arrives; earlier text is not replayed.
        bus.send(ChatEvent::TextDelta { delta: "!".into() })
            .unwrap();
        match late.recv().await.unwrap() {
            ChatEvent::TextDelta { delta } => assert_eq!(delta, "!"),
            other => panic!("expected live delta, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn snapshot_carries_pending_approval_and_clears_on_done() {
        let (bus, _ignored) = ChatEventBus::channel(16);
        bus.send(ChatEvent::TurnStart { turn: 2 }).unwrap();
        bus.send(ChatEvent::ApprovalAsk {
            request_id: "req-1".into(),
            tool_name: "bash".into(),
            permissions: "danger-full-access".into(),
            justification: "needs network".into(),
            command: Some("curl".into()),
            rememberable: true,
            task_id: Some(7),
        })
        .unwrap();
        let snapshot = bus.snapshot();
        assert!(snapshot.busy);
        assert_eq!(snapshot.approvals.len(), 1);
        assert_eq!(snapshot.approvals[0].request_id, "req-1");
        assert_eq!(snapshot.approvals[0].tool_name, "bash");
        assert_eq!(snapshot.approvals[0].command.as_deref(), Some("curl"));
        assert!(snapshot.approvals[0].rememberable);
        assert_eq!(snapshot.approvals[0].task_id, Some(7));

        bus.send(ChatEvent::Done {
            duration_ms: None,
            input_tokens: None,
            cache_read_tokens: None,
            cache_write_tokens: None,
            total_tokens: None,
            output_tokens: None,
            provider: None,
            model: None,
            first_token_ms: None,
            decode_ms: None,
            context_window: None,
            pressure_tokens: None,
            system_tokens: None,
            tools_tokens: None,
            message_tokens: None,
            skills_tokens: None,
            mcp_tokens: None,
            subagent_tokens: None,
        })
        .unwrap();
        let idle = bus.snapshot();
        assert!(!idle.busy);
        assert!(idle.approvals.is_empty());
        assert_eq!(idle.text, "");
    }

    #[test]
    fn plan_review_wire_carries_worker_task_and_subagent_ids() {
        let event = ChatEvent::PlanReviewAsk {
            request_id: "r1".into(),
            plan: "# Plan".into(),
            title: "Plan".into(),
            path: None,
            task_id: Some(7),
            sub_agent_id: Some(9),
        };
        let value: Value = serde_json::from_str(&event.to_json()).unwrap();
        assert_eq!(value["type"], "plan-review-ask");
        assert_eq!(value["request_id"], "r1");
        assert_eq!(value["taskId"], 7);
        assert_eq!(value["subAgentId"], 9);
        let round: ChatEvent = serde_json::from_value(value).unwrap();
        assert!(matches!(
            round,
            ChatEvent::PlanReviewAsk {
                task_id: Some(7),
                sub_agent_id: Some(9),
                ..
            }
        ));

        let (bus, _rx) = ChatEventBus::channel(4);
        let _ = bus.send(event);
        let snapshot = bus.snapshot();
        assert_eq!(snapshot.plan_reviews[0].task_id, Some(7));
        assert_eq!(snapshot.plan_reviews[0].sub_agent_id, Some(9));
        let wire: Value = serde_json::from_str(&snapshot.to_json()).unwrap();
        assert_eq!(wire["plan_reviews"][0]["taskId"], 7);
        assert_eq!(wire["plan_reviews"][0]["subAgentId"], 9);
    }
}
