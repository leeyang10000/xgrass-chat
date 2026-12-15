//! Turn/step loop over one JSONL session.
//!
//! Lifecycle invariants copied from DeepSeek Harness `dsh-agent-loop`:
//! one turn claims queued input, every model call is one step, assistant
//! messages and tool results are logged in order, and a terminal usage/`finish`
//! chunk always reaches the log before the step closes.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::compaction::{
    build_archive, resolve_compact_spec, CompactionArchiver, CompactionEngine, CompactionOutcome,
    SummaryRouteResolver,
};
use crate::host::{HostFs, HostShell};
use crate::llm::estimate::{
    estimate_message, estimate_system_prompt_breakdown, estimate_tool_breakdown,
};
use crate::llm::{
    codes, AssistantStreamRecord, ContentBlock, FinishReason, GenerateOptions, LlmCallConfig,
    LlmError, LlmFailure, LlmRuntime, Message, ModelProfile, ProviderRoute, StreamChunk,
    TokenUsage, ToolHistory, ToolHistoryUpdate, ToolSchema,
};
use crate::memory::MemorySnapshot;
use crate::session::{now_ms, AppendOptions, Session, SessionError, SurfaceOp};
use crate::workspace_changes::TurnRecorder;
use crate::tool::{
    tool_result_event_data, ToolCallRequest, ToolContext, ToolOutcome, ToolPipeline,
};

/// Why a turn ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum TurnEndReason {
    /// The turn completed normally.
    Completed,
    /// A cancellation interrupted the turn.
    Aborted { reason: CancelCause },
    /// Pre-step rejected the turn.
    Blocked,
    /// The turn failed.
    Error { error: LlmFailure },
    /// At least one step reached its output ceiling.
    MaxTokens,
    /// A crash/orphan closer.
    Interrupted,
    /// A fork seed closed an open turn.
    Forked,
}

/// Why a turn was cancelled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum CancelCause {
    User,
    Parent,
    Hook { reason: String },
    Disposed,
    Legacy,
}

/// Events the shell adapts into its own wire events.
#[derive(Clone, Debug)]
pub enum AgentEvent {
    TurnStart {
        turn: u64,
    },
    TurnEnd {
        turn: u64,
        reason: TurnEndReason,
    },
    StepStart {
        turn: u64,
        step: u64,
    },
    StepEnd {
        turn: u64,
        step: u64,
    },
    TextDelta {
        index: u32,
        text: String,
    },
    ReasoningDelta {
        index: u32,
        text: String,
    },
    ToolCallDelta {
        index: u32,
        id: String,
        name: Option<String>,
        arguments_delta: String,
    },
    Usage {
        usage: TokenUsage,
    },
    ToolStart {
        call_id: String,
        name: String,
        arguments: String,
    },
    ToolEnd {
        call_id: String,
        name: String,
        outcome: ToolOutcome,
    },
    Timing {
        turn: u64,
        step: u64,
        provider: String,
        model: String,
        first_token_ms: Option<u64>,
        decode_ms: Option<u64>,
        duration_ms: u64,
    },
    /// Heuristic composition of the request that just went out, for the
    /// occupancy panel. Not billed tokens.
    ContextBreakdown {
        system_tokens: u64,
        tools_tokens: u64,
        message_tokens: u64,
        skills_tokens: u64,
        mcp_tokens: u64,
        subagent_tokens: u64,
    },
    Mode {
        active: bool,
        pending: bool,
    },
    /// A non-empty turn-end workspace change summary was recorded.
    WorkspaceChanges {
        summary: Value,
    },
    /// A compaction pass started (prune and/or checkpoint summarization).
    CompactionStart {
        turn: u64,
        step: u64,
    },
    /// A compaction pass finished.
    CompactionEnd {
        turn: u64,
        step: u64,
        shadowed: usize,
        summary: String,
    },
    Error {
        message: String,
    },
}

/// Event sink the shells provide.
pub type EventSink = Arc<dyn Fn(AgentEvent) + Send + Sync>;

/// Where queued input wakes the loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendMode {
    /// Start a new turn after the current one.
    NextTurn,
    /// Continue the current turn at the next step.
    NextStep,
}

#[derive(Default)]
struct Inbox {
    next_turn: Vec<Message>,
    next_step: Vec<Message>,
}

impl Inbox {
    fn is_empty(&self) -> bool {
        self.next_turn.is_empty() && self.next_step.is_empty()
    }

    fn take_next_turn(&mut self) -> Vec<Message> {
        std::mem::take(&mut self.next_turn)
    }

    fn take_next_step(&mut self) -> Vec<Message> {
        std::mem::take(&mut self.next_step)
    }
}

/// How many times one mid-stream transport failure may replay the same step.
const TRANSPORT_RETRIES: usize = 3;
/// Delays after the first, second and third transport failure. Matches the
/// SSE connect retry schedule.
const TRANSPORT_BACKOFF: [Duration; TRANSPORT_RETRIES] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];

/// Outcome of one model step.
enum StepResult {
    Completed,
    Continued,
    MaxTokens,
    Concluded,
}

/// The harness agent for one session.
pub struct AgentLoop {
    session: Session,
    runtime: Arc<LlmRuntime>,
    route: ProviderRoute,
    profile: ModelProfile,
    pipeline: ToolPipeline,
    host: Arc<dyn HostFs>,
    shell: Arc<dyn HostShell>,
    reasoning_effort: Option<String>,
    max_tokens: Option<u64>,
    temperature: Option<f64>,
    inbox: Inbox,
    sink: EventSink,
    cancel: CancellationToken,
    turn: u64,
    step: u64,
    system_prompt_logged: bool,
    last_system_prompt: String,
    plan: Option<Arc<crate::plan_todo::PlanMode>>,
    last_plan_active: bool,
    external: Option<Arc<std::sync::Mutex<Vec<(Message, SendMode)>>>>,
    /// Tool declarations active at the first request of this session log.
    tool_baseline: Vec<ToolSchema>,
    /// Tools currently declared in the session (baseline plus additions).
    tool_known: BTreeMap<String, ToolSchema>,
    /// Developer-message additions folded into `ToolHistory.updates`.
    tool_updates: Vec<ToolHistoryUpdate>,
    tools_initialized: bool,
    /// Billed prompt size of the latest completed request, when reported.
    last_billed_input: Option<u64>,
    /// Delays between transport retries of one step. Kept as a field so tests
    /// can shrink the schedule without changing production behavior.
    transport_backoff: [Duration; TRANSPORT_RETRIES],
    /// Rebuilds the route of the last model that actually answered, so
    /// compaction does not summarize with a model that has not replied yet.
    summary_route_resolver: Option<SummaryRouteResolver>,
    /// Base prompt without the memory section; stays stable across CRUD.
    base_system_prompt: String,
    /// Rendered memory snapshot for new sessions and post-compaction heads.
    memory: Option<Arc<dyn MemorySnapshot>>,
    /// Background sink for the markdown snapshot of each compaction.
    archiver: Option<Arc<dyn CompactionArchiver>>,
    /// Per-turn workspace change recorder; snapshots on TurnStart and records
    /// a `workspace/changes` event on TurnEnd when files changed.
    workspace_changes: Option<Arc<TurnRecorder>>,
}

impl AgentLoop {
    /// Build an agent over an existing session.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        session: Session,
        runtime: Arc<LlmRuntime>,
        route: ProviderRoute,
        profile: ModelProfile,
        pipeline: ToolPipeline,
        host: Arc<dyn HostFs>,
        shell: Arc<dyn HostShell>,
        system_prompt: impl Into<String>,
        sink: EventSink,
    ) -> Self {
        let turn = session
            .events()
            .iter()
            .filter(|event| event.kind == "turn/start")
            .filter_map(|event| event.data.get("turn").and_then(Value::as_u64))
            .max()
            .unwrap_or(0);
        let base_system_prompt: String = system_prompt.into();
        Self {
            session,
            runtime,
            route,
            profile,
            pipeline,
            host,
            shell,
            reasoning_effort: None,
            max_tokens: None,
            temperature: None,
            inbox: Inbox::default(),
            sink,
            cancel: CancellationToken::new(),
            turn,
            step: 0,
            system_prompt_logged: false,
            last_system_prompt: String::new(),
            plan: None,
            last_plan_active: false,
            external: None,
            tool_baseline: Vec::new(),
            tool_known: BTreeMap::new(),
            tool_updates: Vec::new(),
            tools_initialized: false,
            last_billed_input: None,
            transport_backoff: TRANSPORT_BACKOFF,
            summary_route_resolver: None,
            base_system_prompt,
            memory: None,
            archiver: None,
            workspace_changes: None,
        }
    }

    /// Attach the shared inbox the shell pushes follow-ups and steers into.
    pub fn set_external_inbox(&mut self, inbox: Arc<std::sync::Mutex<Vec<(Message, SendMode)>>>) {
        self.external = Some(inbox);
    }

    /// Deliver a message directly, waking the loop.
    pub fn enqueue(&mut self, message: Message, mode: SendMode) {
        self.send(message, mode);
    }

    /// Attach the Plan-mode state machine. The runtime's in-memory mode is the
    /// baseline, so a fresh startup (Agent) ignores stale `plan/mode` entries in
    /// the session log.
    pub fn set_plan_mode(&mut self, plan: Arc<crate::plan_todo::PlanMode>) {
        self.last_plan_active = plan.active();
        self.plan = Some(plan);
    }

    /// Current Plan projection, when Plan mode is attached.
    pub fn plan_projection(&self) -> Option<crate::plan_todo::PlanProjection> {
        self.plan.as_ref().map(|plan| plan.projection())
    }

    /// Access the underlying session.
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// Access the session mutably (plan/todo plugins append log-only events).
    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    /// Replace the model route between turns.
    pub fn set_route(&mut self, route: ProviderRoute, profile: ModelProfile) {
        self.route = route;
        self.profile = profile;
    }

    /// Attach the resolver that rebuilds the last answered model's route.
    pub fn set_summary_route_resolver(&mut self, resolver: Option<SummaryRouteResolver>) {
        self.summary_route_resolver = resolver;
    }

    /// Attach the global memory snapshot used for the first system head and
    /// after each compaction.
    pub fn set_memory_snapshot(&mut self, memory: Arc<dyn MemorySnapshot>) {
        self.memory = Some(memory);
    }

    /// Attach the sink that archives each compacted transcript.
    pub fn set_compaction_archiver(&mut self, archiver: Arc<dyn CompactionArchiver>) {
        self.archiver = Some(archiver);
    }

    /// Attach the workspace change recorder shared with the pipeline's
    /// [`crate::workspace_changes::WorkspaceChangesGate`].
    pub fn set_workspace_changes(&mut self, recorder: Arc<TurnRecorder>) {
        self.workspace_changes = Some(recorder);
    }

    /// Replace the reasoning effort between turns.
    pub fn set_reasoning_effort(&mut self, effort: Option<String>) {
        self.reasoning_effort = effort;
    }

    /// Set an explicit output cap.
    pub fn set_max_tokens(&mut self, max_tokens: Option<u64>) {
        self.max_tokens = max_tokens;
    }

    /// Set temperature.
    pub fn set_temperature(&mut self, temperature: Option<f64>) {
        self.temperature = temperature;
    }

    /// Replace the base system prompt; it is logged at the next step of a
    /// brand-new session. Existing sessions keep their logged head.
    pub fn set_system_prompt(&mut self, prompt: impl Into<String>) {
        self.base_system_prompt = prompt.into();
    }

    /// Replace the tool pipeline.
    pub fn set_pipeline(&mut self, pipeline: ToolPipeline) {
        self.pipeline = pipeline;
    }

    /// Queue input. `wake` is accepted for DSH-compatible call sites; a queued
    /// message always wakes this driver.
    pub fn send(&mut self, message: Message, mode: SendMode) {
        match mode {
            SendMode::NextTurn => self.inbox.next_turn.push(message),
            SendMode::NextStep => self.inbox.next_step.push(message),
        }
    }

    /// Queue a follow-up that opens a new turn.
    pub fn followup(&mut self, message: Message) {
        self.send(message, SendMode::NextTurn);
    }

    /// Queue a steering message for the next step.
    pub fn steer(&mut self, message: Message) {
        self.send(message, SendMode::NextStep);
    }

    /// Inject a message without waking (matches DSH `inject`).
    pub fn inject(&mut self, message: Message) {
        self.inbox.next_step.push(message);
    }

    /// Whether work is pending.
    pub fn has_pending(&self) -> bool {
        !self.inbox.is_empty()
    }

    /// Move shell-injected messages into the queue. A subagent driver uses this
    /// to wake an idle child; during a running turn the loop drains the same
    /// inbox itself at each step boundary.
    pub fn drain_external_into_inbox(&mut self) {
        self.drain_external();
    }

    /// Cancel the live turn.
    pub fn abort(&self) {
        self.cancel.cancel();
    }

    /// Close a turn whose `run()` future was dropped mid-flight (a steering
    /// send cancels the live step that way, so `run_turn` never reached its own
    /// `turn/end`). Records the abort and emits `TurnEnd` so replay and live
    /// views both see the cut-off round as finished. A no-op when no turn is open.
    pub fn close_interrupted_turn(&mut self) {
        let open = self
            .session
            .events()
            .iter()
            .rev()
            .find(|event| event.kind == "turn/start" || event.kind == "turn/end")
            .is_some_and(|event| event.kind == "turn/start");
        if !open {
            return;
        }
        let turn = self.turn;
        let reason = TurnEndReason::Aborted {
            reason: CancelCause::User,
        };
        let reason_value =
            serde_json::to_value(&reason).unwrap_or_else(|_| json!({ "kind": "error" }));
        let _ = self.append(
            "turn/end",
            json!({ "turn": turn, "reason": reason_value }),
            false,
        );
        self.emit(AgentEvent::TurnEnd { turn, reason });
    }

    /// The cancellation token observed by adapters/tools.
    pub fn cancel_token(&self) -> CancellationToken {
        self.cancel.clone()
    }

    /// Replace the loop's cancellation token with a shell-owned one.
    pub fn set_cancel_token(&mut self, token: CancellationToken) {
        self.cancel = token;
    }

    /// Drain every pending turn. Returns the first fatal error after it has been
    /// logged; ordinary turn failures are recorded in `turn/end` and contained.
    pub async fn run(&mut self) -> Result<(), LlmError> {
        while !self.inbox.is_empty() {
            self.turn += 1;
            let turn = self.turn;
            self.step = 0;
            self.append("turn/start", json!({ "turn": turn }), false)?;
            self.emit(AgentEvent::TurnStart { turn });
            if let Some(recorder) = self.workspace_changes.clone() {
                recorder.start_turn(turn).await;
            }
            let reason = self.run_turn(turn).await;
            if let Some(recorder) = self.workspace_changes.clone() {
                if let Some(summary) = recorder.finish_turn(turn).await {
                    if let Ok(value) = serde_json::to_value(&summary) {
                        let _ = self.append("workspace/changes", value.clone(), false);
                        self.emit(AgentEvent::WorkspaceChanges { summary: value });
                    }
                }
            }
            let reason_value =
                serde_json::to_value(&reason).unwrap_or_else(|_| json!({ "kind": "error" }));
            self.append(
                "turn/end",
                json!({ "turn": turn, "reason": reason_value }),
                false,
            )?;
            self.emit(AgentEvent::TurnEnd {
                turn,
                reason: reason.clone(),
            });
            // A cancelled run ends here. The shell resets the token before it
            // starts a new loop; keeping this loop alive would replace a token
            // that an interrupt (or an abort) still holds, and the queued turn
            // would keep running with nobody able to stop it.
            if matches!(
                reason,
                TurnEndReason::Aborted { .. } | TurnEndReason::Error { .. }
            ) {
                break;
            }
        }
        Ok(())
    }

    async fn run_turn(&mut self, turn: u64) -> TurnEndReason {
        let first = self.inbox.take_next_turn();
        if first.is_empty() && self.inbox.next_step.is_empty() {
            return TurnEndReason::Completed;
        }
        // Log the system prompt before the first admitted user message so the
        // surface starts with its protected `system/message` head.
        self.ensure_system_prompt(turn, 0);
        let mut pending = Vec::new();
        let mut step = 0u64;
        let mut reason = TurnEndReason::Completed;
        loop {
            step += 1;
            self.step = step;
            self.append("step/start", json!({ "turn": turn, "step": step }), false)
                .ok();
            self.emit(AgentEvent::StepStart { turn, step });
            if step == 1 {
                self.admit_user_messages(turn, step, &first);
            } else {
                self.admit_user_messages(turn, step, &pending);
                pending.clear();
            }
            let result = self.step_with_overflow_retry(turn, step).await;
            self.append("step/end", json!({ "turn": turn, "step": step }), false)
                .ok();
            self.emit(AgentEvent::StepEnd { turn, step });
            match result {
                Ok(StepResult::MaxTokens) => {
                    reason = TurnEndReason::MaxTokens;
                }
                Ok(StepResult::Completed) => {
                    reason = TurnEndReason::Completed;
                }
                Ok(StepResult::Concluded) => {
                    reason = TurnEndReason::Completed;
                    break;
                }
                Ok(StepResult::Continued) => {}
                Err(error) => {
                    reason = TurnEndReason::Error {
                        error: error.failure.clone(),
                    };
                    self.emit(AgentEvent::Error {
                        message: error.failure.message.clone(),
                    });
                    break;
                }
            }
            if self.cancel.is_cancelled() {
                reason = TurnEndReason::Aborted {
                    reason: CancelCause::User,
                };
                break;
            }
            self.drain_external();
            let steering = self.inbox.take_next_step();
            let continue_step = matches!(reason, TurnEndReason::MaxTokens)
                || matches!(result, Ok(StepResult::Continued))
                || !steering.is_empty();
            if !continue_step {
                // A pending `next_turn` message is handled by `run`.
                break;
            }
            pending = steering;
        }
        reason
    }

    fn drain_external(&mut self) {
        let Some(external) = self.external.clone() else {
            return;
        };
        let pending = std::mem::take(&mut *external.lock().expect("external inbox lock"));
        for (message, mode) in pending {
            self.send(message, mode);
        }
    }

    fn admit_user_messages(&mut self, turn: u64, step: u64, messages: &[Message]) {
        for message in messages {
            let _ = (turn, step);
            if let Ok(value) = serde_json::to_value(message) {
                let _ = self
                    .session
                    .append_surface("user/message", value, SurfaceOp::Append);
            }
        }
    }

    async fn step(&mut self, turn: u64, step: u64) -> Result<StepResult, LlmError> {
        if let Some(plan) = self.plan.clone() {
            let _ = plan.apply_at_step_boundary();
            let active = plan.active();
            if active != self.last_plan_active {
                self.last_plan_active = active;
                self.append("plan/mode", json!({ "active": active }), false)?;
                let narration = crate::plan_todo::plan_narration(active);
                if let Ok(value) = serde_json::to_value(&narration) {
                    self.append_surface("user/message", value, SurfaceOp::Append)?;
                }
                self.emit(AgentEvent::Mode {
                    active,
                    pending: plan.projection().pending,
                });
            }
        }
        self.ensure_system_prompt(turn, step);
        let tools = self.pipeline.schemas();
        self.compact_pressure(turn, step, &tools).await;
        self.log_request_header(turn, step)?;
        self.log_request_context(turn, step)?;

        self.track_tool_changes(turn, step, &tools)?;
        let messages = self.session.derive_messages();
        let mut options = GenerateOptions::new(self.route.id.clone(), self.profile.id.clone());
        options.reasoning_effort = self.reasoning_effort.clone();
        options.messages = messages;
        options.tools = tools;
        options.tool_history = Some(ToolHistory {
            tools: self.tool_baseline.clone(),
            updates: self.tool_updates.clone(),
        });
        options.temperature = self.temperature;
        options.max_tokens = self.max_tokens;
        options.session_id = Some(self.session.id().to_string());
        options.cancel = Some(self.cancel.clone());

        let started = Instant::now();
        let mut first_token_at: Option<Instant> = None;
        let mut first_token_ms = None;
        let mut finish_reason: Option<FinishReason> = None;
        let mut usage = TokenUsage::zero();
        let mut saw_usage = false;
        let mut records = Vec::new();
        let mut blocks: BTreeMap<u32, BlockAccum> = BTreeMap::new();
        let mut order: Vec<u32> = Vec::new();

        // A cancel can arrive while the provider is still opening the HTTP
        // stream. Race the connect against the token too, not just `next()`.
        if self.cancel.is_cancelled() {
            return Ok(StepResult::Completed);
        }
        let cancel = self.cancel.clone();
        let connecting = self.runtime.stream(&self.route, &self.profile, options);
        let stream = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Ok(StepResult::Completed),
            result = connecting => result,
        };
        let mut stream = match stream {
            Ok(stream) => stream,
            Err(error) => {
                // The adapter reports a cancelled connect as ABORTED. The
                // token proves it was our cancel, so close the step as a
                // normal abort instead of a provider failure.
                if error.code_str() == codes::ABORTED && self.cancel.is_cancelled() {
                    return Ok(StepResult::Completed);
                }
                self.emit(AgentEvent::Error {
                    message: error.failure.message.clone(),
                });
                return Err(error);
            }
        };

        use futures::StreamExt;
        // The adapter streams wake on cancellation too, but a provider can sit
        // silent for a long time while it thinks. Racing the token here means
        // cancel always interrupts the step, whatever the adapter.
        let cancel = self.cancel.clone();
        loop {
            let item = tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    finish_reason = Some(FinishReason::Aborted {
                        failure: LlmFailure::new(codes::ABORTED, "request aborted"),
                    });
                    break;
                }
                item = stream.next() => item,
            };
            let Some(item) = item else {
                break;
            };
            let chunk = match item {
                Ok(chunk) => chunk,
                Err(error) => {
                    self.emit(AgentEvent::Error {
                        message: error.failure.message.clone(),
                    });
                    finish_reason = Some(FinishReason::Error {
                        failure: error.failure.clone(),
                    });
                    break;
                }
            };
            if first_token_at.is_none()
                && matches!(
                    chunk,
                    StreamChunk::TextDelta { .. }
                        | StreamChunk::ReasoningDelta { .. }
                        | StreamChunk::ToolCallDelta { .. }
                )
            {
                first_token_at = Some(Instant::now());
                first_token_ms = Some(started.elapsed().as_millis() as u64);
            }
            records.push(AssistantStreamRecord::Chunk {
                time: now_ms(),
                chunk: chunk.clone(),
            });
            match &chunk {
                StreamChunk::BlockStart { index, block_type } => {
                    blocks.entry(*index).or_insert_with(|| BlockAccum {
                        block_type: block_type.clone(),
                        text: String::new(),
                        id: String::new(),
                        name: String::new(),
                        arguments: String::new(),
                        block: None,
                    });
                    if !order.contains(index) {
                        order.push(*index);
                    }
                }
                StreamChunk::TextDelta { index, text } => {
                    let entry = blocks.entry(*index).or_insert_with(|| BlockAccum {
                        block_type: "text".into(),
                        text: String::new(),
                        id: String::new(),
                        name: String::new(),
                        arguments: String::new(),
                        block: None,
                    });
                    entry.text.push_str(text);
                    self.emit(AgentEvent::TextDelta {
                        index: *index,
                        text: text.clone(),
                    });
                }
                StreamChunk::ReasoningDelta { index, text } => {
                    let entry = blocks.entry(*index).or_insert_with(|| BlockAccum {
                        block_type: "reasoning".into(),
                        text: String::new(),
                        id: String::new(),
                        name: String::new(),
                        arguments: String::new(),
                        block: None,
                    });
                    entry.text.push_str(text);
                    self.emit(AgentEvent::ReasoningDelta {
                        index: *index,
                        text: text.clone(),
                    });
                }
                StreamChunk::ToolCallDelta {
                    index,
                    id,
                    name,
                    arguments_delta,
                } => {
                    let entry = blocks.entry(*index).or_insert_with(|| BlockAccum {
                        block_type: "tool-call".into(),
                        text: String::new(),
                        id: String::new(),
                        name: String::new(),
                        arguments: String::new(),
                        block: None,
                    });
                    if !id.is_empty() {
                        entry.id = id.clone();
                    }
                    if let Some(name) = name {
                        entry.name = name.clone();
                    }
                    entry.arguments.push_str(arguments_delta);
                    if !order.contains(index) {
                        order.push(*index);
                    }
                    self.emit(AgentEvent::ToolCallDelta {
                        index: *index,
                        id: id.clone(),
                        name: name.clone(),
                        arguments_delta: arguments_delta.clone(),
                    });
                }
                StreamChunk::BlockEnd { index, block } => {
                    let entry = blocks.entry(*index).or_insert_with(|| BlockAccum {
                        block_type: "text".into(),
                        text: String::new(),
                        id: String::new(),
                        name: String::new(),
                        arguments: String::new(),
                        block: None,
                    });
                    entry.block = Some(block.clone());
                }
                StreamChunk::Usage { usage: reported } => {
                    usage = reported.clone();
                    saw_usage = true;
                    self.last_billed_input = Some(reported.billed_input());
                    self.emit(AgentEvent::Usage {
                        usage: reported.clone(),
                    });
                }
                StreamChunk::Finish { reason, .. } => {
                    finish_reason = Some(reason.clone());
                }
            }
        }

        let reason = finish_reason.unwrap_or(FinishReason::Stop);
        let duration_ms = started.elapsed().as_millis() as u64;
        let decode_ms = first_token_at.map(|at| at.elapsed().as_millis() as u64);

        // Close any blocks that the adapter did not explicitly close.
        let content = assemble_blocks(&mut blocks, &order);
        let interrupted = matches!(reason, FinishReason::Aborted { .. });

        match &reason {
            FinishReason::Error { failure } | FinishReason::Aborted { failure } => {
                if interrupted && !content.is_empty() {
                    let message =
                        Message::assistant(content, self.route.id.clone(), self.profile.id.clone());
                    let mut data = json!({
                        "turn": turn,
                        "step": step,
                        "message": message,
                        "stream": records,
                        "interrupted": true,
                    });
                    if saw_usage {
                        data["usage"] = json!(usage);
                    }
                    self.append_surface("assistant/message", data, SurfaceOp::Append)?;
                } else {
                    self.append(
                        "assistant/attempt",
                        json!({ "turn": turn, "step": step, "stream": records }),
                        true,
                    )?;
                }
                self.append_timing(turn, step, first_token_ms, decode_ms, duration_ms)?;
                // A user cancel is not a failure: let `run_turn` see the
                // cancelled token and close the turn as Aborted.
                if matches!(reason, FinishReason::Aborted { .. }) && self.cancel.is_cancelled() {
                    return Ok(StepResult::Completed);
                }
                return Err(LlmError::new(failure.clone()));
            }
            _ => {}
        }

        let message = Message::assistant(
            content.clone(),
            self.route.id.clone(),
            self.profile.id.clone(),
        );
        let mut data = json!({
            "turn": turn,
            "step": step,
            "message": message,
            "stream": records,
        });
        if saw_usage {
            data["usage"] = json!(usage);
        }
        self.append_surface("assistant/message", data, SurfaceOp::Append)?;
        self.append_timing(turn, step, first_token_ms, decode_ms, duration_ms)?;

        if matches!(reason, FinishReason::MaxTokens) {
            return Ok(StepResult::MaxTokens);
        }
        if let FinishReason::Aborted { .. } = reason {
            return Ok(StepResult::Completed);
        }

        let tool_calls: Vec<(String, String, String)> = content
            .iter()
            .filter_map(|block| match block {
                ContentBlock::ToolCall {
                    id,
                    name,
                    arguments,
                } => Some((id.clone(), name.clone(), arguments.clone())),
                _ => None,
            })
            .collect();
        if tool_calls.is_empty() {
            return Ok(StepResult::Completed);
        }

        let mut continued = false;
        let mut conclude = false;
        for (call_id, name, arguments) in tool_calls {
            self.append(
                "tool/call",
                json!({
                    "turn": turn,
                    "step": step,
                    "callId": call_id,
                    "name": name,
                    "arguments": arguments,
                }),
                false,
            )?;
            self.emit(AgentEvent::ToolStart {
                call_id: call_id.clone(),
                name: name.clone(),
                arguments: arguments.clone(),
            });
            let ctx = ToolContext {
                call_id: call_id.clone(),
                // The host owns the effective cwd: it follows a model switch
                // (workspace root) and a worker's per-task directory.
                cwd: self.host.cwd().to_path_buf(),
                host: self.host.clone(),
                shell: self.shell.clone(),
                cancel: Some(self.cancel.clone()),
                plan_mode: false,
            };
            let request = ToolCallRequest {
                id: call_id.clone(),
                name: name.clone(),
                arguments,
            };
            // A tool may sit in an await the tool itself never cancels (an MCP
            // round trip, a process that ignores the token). Race it with the
            // turn token so cancel ends the step instead of waiting: the tool
            // future is dropped and the child driver repairs the dangling call.
            let cancel = self.cancel.clone();
            let outcome = tokio::select! {
                biased;
                _ = cancel.cancelled() => break,
                outcome = self.pipeline.execute(&ctx, &request) => outcome,
            };
            self.emit(AgentEvent::ToolEnd {
                call_id: call_id.clone(),
                name: name.clone(),
                outcome: outcome.clone(),
            });
            let data = tool_result_event_data(turn, step, &call_id, &outcome);
            self.append_surface("tool/result", data, SurfaceOp::Append)?;
            for (kind, value) in outcome.log_events.clone() {
                self.append(&kind, value, true)?;
            }
            if let Some(context) = outcome.additional_context.clone() {
                self.inbox.next_step.push(context);
            }
            if outcome.conclude_turn {
                conclude = true;
            }
            continued = true;
        }
        if conclude {
            Ok(StepResult::Concluded)
        } else if continued {
            Ok(StepResult::Continued)
        } else {
            Ok(StepResult::Completed)
        }
    }

    /// Log developer-message tool additions/removals when the dynamic tool set
    /// changes, and fold additions into `ToolHistory.updates` so a replayed
    /// session re-derives the same schema timeline. This is how MCP
    /// `load_tools` appears to the model and in the JSONL log.
    fn track_tool_changes(
        &mut self,
        turn: u64,
        step: u64,
        tools: &[ToolSchema],
    ) -> Result<(), LlmError> {
        let current: BTreeMap<String, ToolSchema> = tools
            .iter()
            .map(|tool| (tool.name.clone(), tool.clone()))
            .collect();
        if !self.tools_initialized {
            self.tool_baseline = tools.to_vec();
            self.tool_known = current;
            self.tools_initialized = true;
            return Ok(());
        }
        let additions: Vec<ToolSchema> = current
            .values()
            .filter(|tool| !self.tool_known.contains_key(&tool.name))
            .cloned()
            .collect();
        let removals: Vec<String> = self
            .tool_known
            .keys()
            .filter(|name| !current.contains_key(*name))
            .cloned()
            .collect();
        if !additions.is_empty() {
            let content = additions
                .iter()
                .map(|tool| ContentBlock::ToolAddition {
                    tool_name: tool.name.clone(),
                })
                .collect();
            let message = Message::developer(content, "tool-additions");
            let message_id = message.id().to_string();
            if let Ok(value) = serde_json::to_value(&message) {
                self.append_surface(
                    "developer/message",
                    json!({ "turn": turn, "step": step, "message": value }),
                    SurfaceOp::Append,
                )?;
            }
            self.tool_updates.push(ToolHistoryUpdate {
                message_id,
                additions,
            });
        }
        if !removals.is_empty() {
            let content = removals
                .iter()
                .map(|name| ContentBlock::ToolRemoval {
                    tool_name: name.clone(),
                })
                .collect();
            let message = Message::developer(content, "tool-removals");
            if let Ok(value) = serde_json::to_value(&message) {
                self.append_surface(
                    "developer/message",
                    json!({ "turn": turn, "step": step, "message": value }),
                    SurfaceOp::Append,
                )?;
            }
        }
        for (name, schema) in current {
            self.tool_known.insert(name, schema);
        }
        Ok(())
    }

    fn effective_system_prompt(&self) -> String {
        let base = if self.plan.as_ref().is_some_and(|plan| plan.active()) {
            format!(
                "{}\n\n{}",
                self.base_system_prompt,
                crate::plan_todo::plan_policy_section()
            )
        } else {
            self.base_system_prompt.clone()
        };
        match self
            .memory
            .as_ref()
            .map(|memory| memory.system_section())
            .filter(|section| !section.trim().is_empty())
        {
            Some(section) => format!("{base}\n\n{section}"),
            None => base,
        }
    }

    /// Text of the session's leading `system/message`, when one is logged.
    fn logged_system_text(&self) -> Option<String> {
        self.session.surface().iter().find_map(|seq| {
            let event = self.session.events().get(*seq as usize)?;
            if event.kind != "system/message" {
                return None;
            }
            let value = event.data.get("message")?;
            serde_json::from_value::<Message>(value.clone())
                .ok()
                .map(|message| message.text("\n"))
        })
    }

    fn write_system_message(&mut self, turn: u64, step: u64, prompt: &str, op: SurfaceOp) {
        let message = Message::system(prompt.to_owned());
        if let Ok(value) = serde_json::to_value(&message) {
            let _ = self.session.append_surface(
                "system/message",
                json!({ "turn": turn, "step": step, "message": value }),
                op,
            );
        }
    }

    fn ensure_system_prompt(&mut self, turn: u64, step: u64) {
        // An existing session keeps the head already in its log: memory CRUD
        // never rewrites it. Only the very first head of a new session carries
        // the current snapshot.
        if let Some(logged) = self.logged_system_text() {
            if !self.system_prompt_logged || logged != self.last_system_prompt {
                self.last_system_prompt = logged;
                self.system_prompt_logged = true;
            }
            return;
        }
        let prompt = self.effective_system_prompt();
        if self.system_prompt_logged && prompt == self.last_system_prompt {
            return;
        }
        self.write_system_message(turn, step, &prompt, SurfaceOp::Append);
        self.last_system_prompt = prompt;
        self.system_prompt_logged = true;
    }

    /// Swap only the leading system node after a compaction. Appending would
    /// leave the stale head in place because compaction protects it.
    fn replace_system_head(&mut self, turn: u64, step: u64) {
        let Some(seq) = self.session.surface().iter().copied().find(|seq| {
            self.session
                .events()
                .get(*seq as usize)
                .is_some_and(|event| event.kind == "system/message")
        }) else {
            return;
        };
        let prompt = self.effective_system_prompt();
        self.write_system_message(
            turn,
            step,
            &prompt,
            SurfaceOp::Replace {
                start_seq: seq,
                end_seq: seq,
            },
        );
        self.last_system_prompt = prompt;
        self.system_prompt_logged = true;
    }

    /// Archive the shadowed transcript and refresh the memory snapshot.
    fn after_compaction(&mut self, turn: u64, step: u64, outcome: &CompactionOutcome) {
        if outcome.shadowed == 0 || outcome.shadowed_seqs.is_empty() {
            return;
        }
        if let Some(archiver) = &self.archiver {
            if let Some(archive) = build_archive(&self.session, outcome) {
                archiver.archive(archive);
            }
        }
        self.replace_system_head(turn, step);
    }

    /// Run one step, recovering from provider-confirmed context overflow by
    /// compacting the surface, and from mid-stream transport failures by
    /// replaying the step.
    async fn step_with_overflow_retry(
        &mut self,
        turn: u64,
        step: u64,
    ) -> Result<StepResult, LlmError> {
        let mut overflow_retries = 0u32;
        let mut transport_retries = 0usize;
        loop {
            match self.step(turn, step).await {
                Err(error)
                    if error.code_str() == codes::CONTEXT_WINDOW_EXCEEDED
                        && overflow_retries < self.overflow_retry_limit() =>
                {
                    overflow_retries += 1;
                    if self.compact_overflow(turn, step).await {
                        continue;
                    }
                    return Err(error);
                }
                // A decode failure after HTTP 200 is usually a dropped
                // connection or proxy hiccup, not a bad request. The failed
                // step only wrote `assistant/attempt`, so replaying it never
                // sends a half assistant message back to the model.
                Err(error)
                    if error.code_str() == codes::TRANSPORT
                        && transport_retries < TRANSPORT_RETRIES =>
                {
                    let delay = self.transport_backoff[transport_retries];
                    transport_retries += 1;
                    tracing::warn!(
                        "turn {turn} step {step}: transport failure, retry {transport_retries}/{TRANSPORT_RETRIES} in {delay:?}: {error}"
                    );
                    tokio::select! {
                        biased;
                        // A cancel during backoff closes the step normally so
                        // the turn records an abort instead of a failure.
                        _ = self.cancel.cancelled() => return Ok(StepResult::Completed),
                        _ = tokio::time::sleep(delay) => continue,
                    }
                }
                other => return other,
            }
        }
    }

    fn overflow_retry_limit(&self) -> u32 {
        self.profile
            .context_window
            .map(|window| {
                resolve_compact_spec(window, self.profile.max_tokens).max_overflow_retries
            })
            .unwrap_or(0)
    }

    /// Prune and, when still over pressure, replace an older balanced span with
    /// one checkpoint. Pressure failures are logged and never fail the turn;
    /// the real request then runs and the overflow path stays as a fallback.
    async fn compact_pressure(&mut self, turn: u64, step: u64, tools: &[ToolSchema]) {
        let Some(window) = self.profile.context_window else {
            return;
        };
        let spec = resolve_compact_spec(window, self.profile.max_tokens);
        let heuristic =
            crate::compaction::measure(&self.session, &self.last_system_prompt, tools).total_tokens;
        let total = self
            .last_billed_input
            .map(|billed| billed.max(heuristic))
            .unwrap_or(heuristic);
        if total < spec.threshold_tokens {
            return;
        }
        // The billed sample describes the pre-compaction surface; later steps
        // must measure what actually remains.
        self.last_billed_input = None;

        self.emit(AgentEvent::CompactionStart { turn, step });
        let runtime = self.runtime.clone();
        let route = self.route.clone();
        let profile = self.profile.clone();
        let tool_history = ToolHistory {
            tools: self.tool_baseline.clone(),
            updates: self.tool_updates.clone(),
        };
        let summary_resolver = self.summary_route_resolver.clone();
        let outcome = {
            let mut engine = CompactionEngine::new(
                &mut self.session,
                &runtime,
                &route,
                &profile,
                self.last_system_prompt.clone(),
                tools.to_vec(),
                Some(tool_history),
                self.cancel.clone(),
                turn,
                step,
            );
            engine.set_summary_route_resolver(summary_resolver);
            engine.run_pressure(&spec, Some(total)).await
        };
        match outcome {
            Ok(Some(outcome)) => {
                self.after_compaction(turn, step, &outcome);
                self.emit(AgentEvent::CompactionEnd {
                    turn,
                    step,
                    shadowed: outcome.shadowed,
                    summary: outcome.summary,
                })
            }
            Ok(None) => self.emit(AgentEvent::CompactionEnd {
                turn,
                step,
                shadowed: 0,
                summary: String::new(),
            }),
            Err(error) => {
                tracing::warn!("compaction: pressure pass failed: {error}");
                self.emit(AgentEvent::CompactionEnd {
                    turn,
                    step,
                    shadowed: 0,
                    summary: String::new(),
                });
            }
        }
    }

    /// Force one balanced compaction after an overflow. Returns whether the
    /// surface actually shrank enough to justify retrying the request.
    async fn compact_overflow(&mut self, turn: u64, step: u64) -> bool {
        let Some(window) = self.profile.context_window else {
            return false;
        };
        let spec = resolve_compact_spec(window, self.profile.max_tokens);
        let tools = self.pipeline.schemas();
        let before = crate::compaction::measure(&self.session, &self.last_system_prompt, &tools);
        self.last_billed_input = None;
        self.emit(AgentEvent::CompactionStart { turn, step });
        let runtime = self.runtime.clone();
        let route = self.route.clone();
        let profile = self.profile.clone();
        let tool_history = ToolHistory {
            tools: self.tool_baseline.clone(),
            updates: self.tool_updates.clone(),
        };
        let summary_resolver = self.summary_route_resolver.clone();
        let outcome = {
            let mut engine = CompactionEngine::new(
                &mut self.session,
                &runtime,
                &route,
                &profile,
                self.last_system_prompt.clone(),
                tools.clone(),
                Some(tool_history),
                self.cancel.clone(),
                turn,
                step,
            );
            engine.set_summary_route_resolver(summary_resolver);
            engine.run_overflow(&spec).await
        };
        match outcome {
            Ok(Some(outcome)) => {
                self.after_compaction(turn, step, &outcome);
                self.emit(AgentEvent::CompactionEnd {
                    turn,
                    step,
                    shadowed: outcome.shadowed,
                    summary: outcome.summary,
                })
            }
            Ok(None) => self.emit(AgentEvent::CompactionEnd {
                turn,
                step,
                shadowed: 0,
                summary: String::new(),
            }),
            Err(error) => {
                tracing::warn!("compaction: overflow recovery failed: {error}");
                self.emit(AgentEvent::CompactionEnd {
                    turn,
                    step,
                    shadowed: 0,
                    summary: String::new(),
                });
            }
        }
        let after = crate::compaction::measure(&self.session, &self.last_system_prompt, &tools);
        after.total_tokens < before.total_tokens || after.nodes.len() < before.nodes.len()
    }

    fn log_request_header(&mut self, turn: u64, step: u64) -> Result<(), LlmError> {
        let tools = self.pipeline.schemas();
        let config = LlmCallConfig {
            provider: self.route.id.clone(),
            model: self.profile.id.clone(),
            reasoning_effort: self.reasoning_effort.clone(),
            temperature: self.temperature,
            max_tokens: self.max_tokens,
            stop: Vec::new(),
        };
        let has_header = self
            .session
            .events()
            .iter()
            .any(|event| event.kind == "request/header");
        let mut header = json!({
            "config": config,
        });
        if !tools.is_empty() {
            header["tools"] = serde_json::to_value(&tools).unwrap_or(Value::Null);
        }
        let reason = if has_header { "change" } else { "initial" };
        self.append(
            "request/header",
            json!({ "header": header, "reason": reason, "turn": turn, "step": step }),
            false,
        )?;
        Ok(())
    }

    fn log_request_context(&mut self, turn: u64, step: u64) -> Result<(), LlmError> {
        let system = estimate_system_prompt_breakdown(&self.last_system_prompt);
        let tools = estimate_tool_breakdown(&self.pipeline.schemas());
        let message_tokens: u64 = self
            .session
            .derive_messages()
            .iter()
            .filter(|message| message.role() != "system")
            .map(estimate_message)
            .sum();
        let subagent_tokens = system.subagent_tokens + tools.subagent_tokens;
        let mut data = json!({
            "provider": self.route.id,
            "model": self.profile.id,
            "turn": turn,
            "step": step,
            "systemTokens": system.system_tokens,
            "toolsTokens": tools.tools_tokens,
            "messageTokens": message_tokens,
        });
        // Optional rows stay out of old logs; a zero means the category has
        // nothing to show and the UI hides it.
        if system.skills_tokens > 0 {
            data["skillsTokens"] = json!(system.skills_tokens);
        }
        if tools.mcp_tokens > 0 {
            data["mcpTokens"] = json!(tools.mcp_tokens);
        }
        if subagent_tokens > 0 {
            data["subagentTokens"] = json!(subagent_tokens);
        }
        if let Some(window) = self.profile.context_window {
            data["contextWindow"] = json!(window);
        }
        self.append("request/context", data, false)?;
        self.emit(AgentEvent::ContextBreakdown {
            system_tokens: system.system_tokens,
            tools_tokens: tools.tools_tokens,
            message_tokens,
            skills_tokens: system.skills_tokens,
            mcp_tokens: tools.mcp_tokens,
            subagent_tokens,
        });
        Ok(())
    }

    fn append_timing(
        &mut self,
        turn: u64,
        step: u64,
        first_token_ms: Option<u64>,
        decode_ms: Option<u64>,
        duration_ms: u64,
    ) -> Result<(), LlmError> {
        self.append(
            "xgrass/timing",
            json!({
                "turn": turn,
                "step": step,
                "provider": self.route.id,
                "model": self.profile.id,
                "firstTokenMs": first_token_ms,
                "decodeMs": decode_ms,
                "durationMs": duration_ms,
            }),
            true,
        )?;
        self.emit(AgentEvent::Timing {
            turn,
            step,
            provider: self.route.id.clone(),
            model: self.profile.id.clone(),
            first_token_ms,
            decode_ms,
            duration_ms,
        });
        Ok(())
    }

    fn append(&mut self, kind: &str, data: Value, ignorable: bool) -> Result<u64, LlmError> {
        self.session
            .append(
                kind,
                data,
                AppendOptions {
                    ignorable,
                    ..Default::default()
                },
            )
            .map_err(session_error)
    }

    fn append_surface(&mut self, kind: &str, data: Value, op: SurfaceOp) -> Result<u64, LlmError> {
        self.session
            .append_surface(kind, data, op)
            .map_err(session_error)
    }

    fn emit(&self, event: AgentEvent) {
        (self.sink)(event);
    }
}

fn session_error(error: SessionError) -> LlmError {
    LlmError::code("SESSION_IO", error.to_string())
}

struct BlockAccum {
    block_type: String,
    text: String,
    id: String,
    name: String,
    arguments: String,
    block: Option<ContentBlock>,
}

fn assemble_blocks(blocks: &mut BTreeMap<u32, BlockAccum>, order: &[u32]) -> Vec<ContentBlock> {
    let mut content = Vec::new();
    for index in order {
        let Some(accum) = blocks.remove(index) else {
            continue;
        };
        if let Some(block) = accum.block {
            content.push(block);
            continue;
        }
        match accum.block_type.as_str() {
            "text" => {
                if !accum.text.is_empty() {
                    content.push(ContentBlock::Text { text: accum.text });
                }
            }
            "reasoning" => {
                if !accum.text.is_empty() {
                    content.push(ContentBlock::Reasoning { text: accum.text });
                }
            }
            "tool-call" => {
                if !accum.name.is_empty() {
                    content.push(ContentBlock::ToolCall {
                        id: accum.id,
                        name: accum.name,
                        arguments: accum.arguments,
                    });
                }
            }
            _ => {}
        }
    }
    content
}

/// Turn-end reason helper used by adapters of this crate.
pub fn turn_end_reason_value(reason: &TurnEndReason) -> Value {
    serde_json::to_value(reason).unwrap_or_else(|_| json!({ "kind": "error" }))
}

/// Map a harness failure to the stable `TurnEndReason::Error` payload.
pub fn turn_error(error: LlmError) -> TurnEndReason {
    TurnEndReason::Error {
        error: error.failure,
    }
}

/// Test helper: build a failure from a code.
pub fn error(code: &str, message: &str) -> LlmError {
    LlmError::code(code, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{StdHostFs, StdHostShell};
    use crate::llm::LlmAdapter;
    use crate::llm::ToolSchema;
    use crate::session::{SessionHeader, SessionStoreConfig, SurfaceOp};
    use crate::tool::{Tool, ToolOutcome};
    use async_trait::async_trait;
    use futures::stream;
    use std::sync::Mutex;

    struct FakeAdapter {
        responses: Mutex<Vec<Vec<StreamChunk>>>,
    }

    #[async_trait]
    impl LlmAdapter for FakeAdapter {
        fn api(&self) -> &'static str {
            "fake"
        }

        async fn stream(
            &self,
            _route: &ProviderRoute,
            _profile: &ModelProfile,
            _options: GenerateOptions,
        ) -> Result<crate::llm::LlmStream, LlmError> {
            let mut responses = self.responses.lock().unwrap();
            let chunks = responses.remove(0);
            Ok(Box::pin(stream::iter(chunks.into_iter().map(Ok))))
        }
    }

    /// Serves pre-scripted streams that may fail mid-body, like a dropped SSE
    /// connection after HTTP 200.
    struct FlakyAdapter {
        responses: Mutex<Vec<Vec<Result<StreamChunk, LlmError>>>>,
    }

    #[async_trait]
    impl LlmAdapter for FlakyAdapter {
        fn api(&self) -> &'static str {
            "fake"
        }

        async fn stream(
            &self,
            _route: &ProviderRoute,
            _profile: &ModelProfile,
            _options: GenerateOptions,
        ) -> Result<crate::llm::LlmStream, LlmError> {
            let mut responses = self.responses.lock().unwrap();
            let chunks = responses.remove(0);
            Ok(Box::pin(stream::iter(chunks)))
        }
    }

    fn text_response(text: &str) -> Vec<StreamChunk> {
        vec![
            StreamChunk::BlockStart {
                index: 0,
                block_type: "text".into(),
            },
            StreamChunk::TextDelta {
                index: 0,
                text: text.into(),
            },
            StreamChunk::BlockEnd {
                index: 0,
                block: ContentBlock::text(text),
            },
            StreamChunk::Usage {
                usage: TokenUsage {
                    input_tokens: 5,
                    output_tokens: 2,
                    total_tokens: Some(7),
                    ..Default::default()
                },
            },
            StreamChunk::Finish {
                reason: FinishReason::Stop,
                replay_state: None,
            },
        ]
    }

    fn tool_response(call_id: &str, name: &str, arguments: &str) -> Vec<StreamChunk> {
        vec![
            StreamChunk::BlockStart {
                index: 0,
                block_type: "tool-call".into(),
            },
            StreamChunk::ToolCallDelta {
                index: 0,
                id: call_id.into(),
                name: Some(name.into()),
                arguments_delta: arguments.into(),
            },
            StreamChunk::BlockEnd {
                index: 0,
                block: ContentBlock::ToolCall {
                    id: call_id.into(),
                    name: name.into(),
                    arguments: arguments.into(),
                },
            },
            StreamChunk::Usage {
                usage: TokenUsage {
                    input_tokens: 5,
                    output_tokens: 1,
                    ..Default::default()
                },
            },
            StreamChunk::Finish {
                reason: FinishReason::ToolCalls,
                replay_state: None,
            },
        ]
    }

    struct UpperTool;

    #[async_trait]
    impl Tool for UpperTool {
        fn schema(&self) -> ToolSchema {
            ToolSchema::new(
                "upper",
                "Uppercase text",
                serde_json::json!({
                    "type": "object",
                    "properties": { "text": { "type": "string" } },
                    "required": ["text"]
                }),
            )
        }

        async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
            ToolOutcome::success(args["text"].as_str().unwrap_or_default().to_uppercase())
        }
    }

    fn setup(
        name: &str,
        responses: Vec<Vec<StreamChunk>>,
        with_tool: bool,
    ) -> (AgentLoop, Arc<Mutex<Vec<AgentEvent>>>) {
        setup_with_window(name, responses, with_tool, 1_000)
    }

    fn setup_with_window(
        name: &str,
        responses: Vec<Vec<StreamChunk>>,
        with_tool: bool,
        context_window: u64,
    ) -> (AgentLoop, Arc<Mutex<Vec<AgentEvent>>>) {
        let root = std::env::temp_dir().join(format!(
            "xgrass-agent-{name}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let config = SessionStoreConfig::new(root.join("sessions"));
        let session = Session::create(config, SessionHeader::new("s1", None)).unwrap();
        let mut runtime = LlmRuntime::new();
        runtime.register(Arc::new(FakeAdapter {
            responses: Mutex::new(responses),
        }));
        let mut pipeline = ToolPipeline::new();
        if with_tool {
            pipeline.register(Arc::new(UpperTool));
        }
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink_events = events.clone();
        let sink: EventSink = Arc::new(move |event| {
            sink_events.lock().unwrap().push(event);
        });
        let agent = AgentLoop::new(
            session,
            Arc::new(runtime),
            ProviderRoute {
                id: "fake".into(),
                api: "fake".into(),
                base_url: "http://localhost".into(),
                ..Default::default()
            },
            ModelProfile {
                id: "fake-model".into(),
                context_window: Some(context_window),
                ..Default::default()
            },
            pipeline,
            Arc::new(StdHostFs::new(&root)),
            Arc::new(StdHostShell::default()),
            "You are a test.",
            sink,
        );
        (agent, events)
    }

    fn setup_adapter(
        name: &str,
        adapter: Arc<dyn LlmAdapter>,
    ) -> (AgentLoop, Arc<Mutex<Vec<AgentEvent>>>) {
        let root = std::env::temp_dir().join(format!(
            "xgrass-agent-{name}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let config = SessionStoreConfig::new(root.join("sessions"));
        let session = Session::create(config, SessionHeader::new("s1", None)).unwrap();
        let mut runtime = LlmRuntime::new();
        let api = adapter.api().to_string();
        runtime.register(adapter);
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink_events = events.clone();
        let sink: EventSink = Arc::new(move |event| {
            sink_events.lock().unwrap().push(event);
        });
        let agent = AgentLoop::new(
            session,
            Arc::new(runtime),
            ProviderRoute {
                id: "fake".into(),
                api,
                base_url: "http://localhost".into(),
                ..Default::default()
            },
            ModelProfile {
                id: "fake-model".into(),
                context_window: Some(1_000),
                ..Default::default()
            },
            ToolPipeline::new(),
            Arc::new(StdHostFs::new(&root)),
            Arc::new(StdHostShell::default()),
            "You are a test.",
            sink,
        );
        (agent, events)
    }

    #[tokio::test]
    async fn a_turn_logs_message_usage_and_timing() {
        let (mut agent, events) = setup("text", vec![text_response("hello")], false);
        agent.followup(Message::user("hi"));
        agent.run().await.unwrap();
        let kinds: Vec<&str> = agent
            .session()
            .events()
            .iter()
            .map(|event| event.kind.as_str())
            .collect();
        assert!(kinds.contains(&"turn/start"));
        assert!(kinds.contains(&"step/start"));
        assert!(kinds.contains(&"assistant/message"));
        assert!(kinds.contains(&"xgrass/timing"));
        assert!(kinds.contains(&"turn/end"));
        let derived = agent.session().derive_messages();
        assert_eq!(derived.last().unwrap().text(""), "hello");
        let assistant = agent
            .session()
            .events()
            .iter()
            .find(|event| event.kind == "assistant/message")
            .unwrap();
        assert_eq!(assistant.data["usage"]["inputTokens"], 5);
        let events = events.lock().unwrap();
        assert!(events
            .iter()
            .any(|event| matches!(event, AgentEvent::TextDelta { .. })));
        assert!(events
            .iter()
            .any(|event| matches!(event, AgentEvent::Timing { .. })));
        let request = agent
            .session()
            .events()
            .iter()
            .find(|event| event.kind == "request/context")
            .unwrap();
        assert!(request.data["systemTokens"].as_u64().unwrap() > 0);
        assert!(request.data["toolsTokens"].as_u64().is_some());
        assert!(request.data["messageTokens"].as_u64().unwrap() > 0);
        // Optional rows stay out of the JSONL when their source is absent.
        assert!(request.data.get("skillsTokens").is_none());
        assert!(request.data.get("mcpTokens").is_none());
        assert!(request.data.get("subagentTokens").is_none());
        let breakdown = events
            .iter()
            .find_map(|event| match event {
                AgentEvent::ContextBreakdown {
                    system_tokens,
                    tools_tokens,
                    message_tokens,
                    skills_tokens,
                    mcp_tokens,
                    subagent_tokens,
                } => Some((
                    *system_tokens,
                    *tools_tokens,
                    *message_tokens,
                    *skills_tokens,
                    *mcp_tokens,
                    *subagent_tokens,
                )),
                _ => None,
            })
            .expect("context breakdown event");
        assert!(breakdown.0 > 0);
        assert_eq!(breakdown.3, 0);
        assert_eq!(breakdown.4, 0);
        assert_eq!(breakdown.5, 0);
        assert!(events
            .iter()
            .any(|event| matches!(event, AgentEvent::ContextBreakdown { .. })));
    }

    #[tokio::test]
    async fn tool_calls_append_call_and_result_and_continue() {
        let (mut agent, _events) = setup(
            "tool",
            vec![
                tool_response("c1", "upper", r#"{"text":"hi"}"#),
                text_response("done"),
            ],
            true,
        );
        agent.followup(Message::user("go"));
        agent.run().await.unwrap();
        let kinds: Vec<&str> = agent
            .session()
            .events()
            .iter()
            .map(|event| event.kind.as_str())
            .collect();
        assert!(kinds.contains(&"tool/call"));
        assert!(kinds.contains(&"tool/result"));
        assert_eq!(
            kinds.iter().filter(|kind| **kind == "step/start").count(),
            2
        );
        let tool_result = agent
            .session()
            .events()
            .iter()
            .find(|event| event.kind == "tool/result")
            .unwrap();
        assert_eq!(tool_result.data["message"]["content"][0]["text"], "HI");
        let derived = agent.session().derive_messages();
        assert_eq!(derived.last().unwrap().text(""), "done");
    }

    #[tokio::test]
    async fn an_aborted_run_stops_instead_of_draining_the_next_turn() {
        struct AbortTool;

        #[async_trait]
        impl Tool for AbortTool {
            fn schema(&self) -> ToolSchema {
                ToolSchema::new("abort", "Cancel the loop", json!({ "type": "object" }))
            }

            async fn execute(&self, ctx: &ToolContext, _args: Value) -> ToolOutcome {
                if let Some(cancel) = &ctx.cancel {
                    cancel.cancel();
                }
                ToolOutcome::success("cancelled")
            }
        }

        let (mut agent, _events) = setup(
            "abort",
            vec![
                tool_response("c1", "abort", "{}"),
                text_response("this turn must not run"),
            ],
            false,
        );
        let mut pipeline = ToolPipeline::new();
        pipeline.register(Arc::new(AbortTool));
        agent.set_pipeline(pipeline);
        agent.followup(Message::user("one"));
        agent.followup(Message::user("two"));
        agent.run().await.unwrap();

        let turns = agent
            .session()
            .events()
            .iter()
            .filter(|event| event.kind == "turn/start")
            .count();
        assert_eq!(turns, 1);
        // The shared token the shell handed us is still cancelled: a new turn
        // must not have replaced it mid-run.
        assert!(agent.cancel.is_cancelled());
        assert!(!agent
            .session()
            .derive_messages()
            .iter()
            .any(|message| message.text("").contains("must not run")));
    }

    struct HungAdapter;

    #[async_trait]
    impl LlmAdapter for HungAdapter {
        fn api(&self) -> &'static str {
            "hung"
        }

        async fn stream(
            &self,
            _route: &ProviderRoute,
            _profile: &ModelProfile,
            _options: GenerateOptions,
        ) -> Result<crate::llm::LlmStream, LlmError> {
            Ok(Box::pin(stream::pending::<Result<StreamChunk, LlmError>>()))
        }
    }

    #[tokio::test]
    async fn cancelling_a_hung_stream_aborts_the_step_promptly() {
        let (mut agent, _events) = setup_adapter("hung", Arc::new(HungAdapter));
        let cancel = agent.cancel_token();
        agent.followup(Message::user("think forever"));
        let started = Instant::now();
        let trigger = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            cancel.cancel();
        });
        agent.run().await.unwrap();
        trigger.await.unwrap();

        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        let end = agent
            .session()
            .events()
            .iter()
            .find(|event| event.kind == "turn/end")
            .expect("turn/end");
        assert_eq!(end.data["reason"]["kind"], "aborted");
    }

    struct ConnectingAdapter;

    #[async_trait]
    impl LlmAdapter for ConnectingAdapter {
        fn api(&self) -> &'static str {
            "connecting"
        }

        async fn stream(
            &self,
            _route: &ProviderRoute,
            _profile: &ModelProfile,
            _options: GenerateOptions,
        ) -> Result<crate::llm::LlmStream, LlmError> {
            // The HTTP request never gets a first byte: this future never
            // resolves, so only racing the connect against the token helps.
            futures::future::pending::<Result<crate::llm::LlmStream, LlmError>>().await
        }
    }

    #[tokio::test]
    async fn cancelling_a_hung_connect_aborts_the_step_promptly() {
        let (mut agent, _events) = setup_adapter("connecting", Arc::new(ConnectingAdapter));
        let cancel = agent.cancel_token();
        agent.followup(Message::user("connect forever"));
        let started = Instant::now();
        let trigger = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            cancel.cancel();
        });
        agent.run().await.unwrap();
        trigger.await.unwrap();

        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        let end = agent
            .session()
            .events()
            .iter()
            .find(|event| event.kind == "turn/end")
            .expect("turn/end");
        assert_eq!(end.data["reason"]["kind"], "aborted");
    }

    #[tokio::test]
    async fn cancelling_a_hung_tool_aborts_the_step_promptly() {
        struct HangingTool;

        #[async_trait]
        impl Tool for HangingTool {
            fn schema(&self) -> ToolSchema {
                ToolSchema::new("hang", "Never finishes", json!({ "type": "object" }))
            }

            async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
                // Ignores `ctx.cancel` on purpose: only racing the tool future
                // with the turn token can end this step.
                std::future::pending::<()>().await;
                unreachable!()
            }
        }

        let (mut agent, _events) = setup(
            "hung-tool",
            vec![tool_response("c1", "hang", "{}"), text_response("after")],
            false,
        );
        let mut pipeline = ToolPipeline::new();
        pipeline.register(Arc::new(HangingTool));
        agent.set_pipeline(pipeline);
        let cancel = agent.cancel_token();
        agent.followup(Message::user("run the tool"));
        let started = Instant::now();
        let trigger = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            cancel.cancel();
        });
        agent.run().await.unwrap();
        trigger.await.unwrap();

        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        let end = agent
            .session()
            .events()
            .iter()
            .find(|event| event.kind == "turn/end")
            .expect("turn/end");
        assert_eq!(end.data["reason"]["kind"], "aborted");
        // The dropped tool future never produced a result.
        assert!(!agent
            .session()
            .events()
            .iter()
            .any(|event| event.kind == "tool/result"));
    }

    #[tokio::test]
    async fn transport_failures_retry_the_same_step() {
        let failure = LlmError::code(codes::TRANSPORT, "error decoding response body");
        let first = vec![
            Ok(StreamChunk::BlockStart {
                index: 0,
                block_type: "text".into(),
            }),
            Ok(StreamChunk::TextDelta {
                index: 0,
                text: "half".into(),
            }),
            Err(failure.clone()),
        ];
        let adapter = Arc::new(FlakyAdapter {
            responses: Mutex::new(vec![
                first,
                vec![Err(failure)],
                text_response("recovered").into_iter().map(Ok).collect(),
            ]),
        });
        let (mut agent, _events) = setup_adapter("transport-retry", adapter);
        // The schedule is what production uses; only its duration shrinks here.
        agent.transport_backoff = [std::time::Duration::ZERO; TRANSPORT_RETRIES];
        agent.followup(Message::user("hi"));
        agent.run().await.unwrap();

        let events = agent.session().events();
        let attempts = events
            .iter()
            .filter(|event| event.kind == "assistant/attempt")
            .count();
        assert_eq!(attempts, 2);
        assert_eq!(
            events
                .iter()
                .filter(|event| event.kind == "assistant/message")
                .count(),
            1
        );
        assert_eq!(
            agent.session().derive_messages().last().unwrap().text(""),
            "recovered"
        );
        let end = events
            .iter()
            .rev()
            .find(|event| event.kind == "turn/end")
            .expect("turn/end");
        assert_eq!(end.data["reason"]["kind"], "completed");
    }

    #[tokio::test]
    async fn transport_failures_stop_after_the_retry_budget() {
        let failure = || LlmError::code(codes::TRANSPORT, "error decoding response body");
        let adapter = Arc::new(FlakyAdapter {
            responses: Mutex::new(
                (0..=TRANSPORT_RETRIES)
                    .map(|_| vec![Err(failure())])
                    .collect(),
            ),
        });
        let (mut agent, _events) = setup_adapter("transport-exhausted", adapter);
        agent.transport_backoff = [std::time::Duration::ZERO; TRANSPORT_RETRIES];
        agent.followup(Message::user("hi"));
        agent.run().await.unwrap();

        let events = agent.session().events();
        assert_eq!(
            events
                .iter()
                .filter(|event| event.kind == "assistant/attempt")
                .count(),
            TRANSPORT_RETRIES + 1
        );
        let end = events
            .iter()
            .rev()
            .find(|event| event.kind == "turn/end")
            .expect("turn/end");
        assert_eq!(end.data["reason"]["kind"], "error");
        assert_eq!(end.data["reason"]["error"]["code"], "TRANSPORT");
        assert_eq!(
            end.data["reason"]["error"]["message"],
            "error decoding response body"
        );
    }

    #[tokio::test]
    async fn pressure_compaction_replaces_an_old_span_with_a_checkpoint() {
        let (mut agent, events) = setup_with_window(
            "compact",
            vec![text_response("handoff summary"), text_response("done")],
            false,
            10_000,
        );
        let old_user = "u".repeat(4_000);
        let old_answer = "a".repeat(4_000);
        let new_user = "n".repeat(8_000);
        {
            let session = agent.session_mut();
            let value = serde_json::to_value(Message::user(old_user)).unwrap();
            session
                .append_surface("user/message", value, SurfaceOp::Append)
                .unwrap();
            let value = json!({
                "message": Message::assistant(
                    vec![ContentBlock::text(old_answer)],
                    "fake",
                    "fake-model",
                )
            });
            session
                .append_surface("assistant/message", value, SurfaceOp::Append)
                .unwrap();
        }
        agent.followup(Message::user(new_user));
        agent.run().await.unwrap();

        let kinds: Vec<&str> = agent
            .session()
            .events()
            .iter()
            .map(|event| event.kind.as_str())
            .collect();
        assert!(kinds.contains(&"compaction/start"));
        assert!(kinds.contains(&"compaction/summary"));
        assert!(kinds.contains(&"compaction/end"));

        let derived = agent.session().derive_messages();
        let checkpoint = derived
            .iter()
            .find(|message| message.source().kind == "compact-checkpoint")
            .expect("checkpoint message");
        assert!(checkpoint.text("\n").contains("handoff summary"));
        assert_eq!(
            derived.last().map(|message| message.text("")),
            Some("done".into())
        );
        let settled = events.lock().unwrap();
        assert!(settled.iter().any(
            |event| matches!(event, AgentEvent::CompactionEnd { shadowed, .. } if *shadowed > 0)
        ));
    }

    #[tokio::test]
    async fn a_new_session_head_carries_the_memory_snapshot() {
        struct FixedMemory;
        impl crate::memory::MemorySnapshot for FixedMemory {
            fn system_section(&self) -> String {
                "## Memories\nDurable facts about the user.\n\n- m1: likes tea".into()
            }
        }
        let (mut agent, _) = setup("memory-new", vec![text_response("ok")], false);
        agent.set_memory_snapshot(Arc::new(FixedMemory));
        agent.followup(Message::user("hi"));
        agent.run().await.unwrap();
        let systems: Vec<_> = agent
            .session()
            .events()
            .iter()
            .filter(|event| event.kind == "system/message")
            .collect();
        assert_eq!(systems.len(), 1);
        let message: Message = serde_json::from_value(systems[0].data["message"].clone()).unwrap();
        assert!(message.text("\n").contains("## Memories"));
        assert!(message.text("\n").contains("- m1: likes tea"));
    }

    #[tokio::test]
    async fn changing_memories_does_not_append_a_second_system_head() {
        struct MutableMemory(Arc<Mutex<String>>);
        impl crate::memory::MemorySnapshot for MutableMemory {
            fn system_section(&self) -> String {
                self.0.lock().unwrap().clone()
            }
        }
        let memory = Arc::new(Mutex::new("- m1: first".to_string()));
        let (mut agent, _) = setup(
            "memory-existing",
            vec![text_response("one"), text_response("two")],
            false,
        );
        agent.set_memory_snapshot(Arc::new(MutableMemory(memory.clone())));
        agent.followup(Message::user("hi"));
        agent.run().await.unwrap();
        *memory.lock().unwrap() = "- m1: second".into();
        agent.followup(Message::user("again"));
        agent.run().await.unwrap();

        let systems: Vec<_> = agent
            .session()
            .events()
            .iter()
            .filter(|event| event.kind == "system/message")
            .collect();
        assert_eq!(systems.len(), 1);
        let message: Message = serde_json::from_value(systems[0].data["message"].clone()).unwrap();
        assert!(message.text("\n").contains("- m1: first"));
        assert!(!message.text("\n").contains("- m1: second"));
    }

    #[tokio::test]
    async fn compaction_refreshes_the_head_and_archives_the_transcript() {
        struct FixedMemory;
        impl crate::memory::MemorySnapshot for FixedMemory {
            fn system_section(&self) -> String {
                "## Memories\n\n- m1: fresh".into()
            }
        }
        struct RecordingArchiver(Arc<Mutex<Vec<crate::compaction::CompactionArchive>>>);
        impl CompactionArchiver for RecordingArchiver {
            fn archive(&self, archive: crate::compaction::CompactionArchive) {
                self.0.lock().unwrap().push(archive);
            }
        }
        let (mut agent, _) = setup_with_window(
            "memory-compact",
            vec![text_response("handoff summary"), text_response("done")],
            false,
            10_000,
        );
        agent.set_memory_snapshot(Arc::new(FixedMemory));
        let archives = Arc::new(Mutex::new(Vec::new()));
        agent.set_compaction_archiver(Arc::new(RecordingArchiver(archives.clone())));
        let old_user = format!("old-question {}", "u".repeat(4_000));
        let old_answer = format!("old-answer {}", "a".repeat(4_000));
        {
            let session = agent.session_mut();
            let value = json!({ "message": Message::system("You are a test.") });
            session
                .append_surface("system/message", value, SurfaceOp::Append)
                .unwrap();
            let value = serde_json::to_value(Message::user(old_user)).unwrap();
            session
                .append_surface("user/message", value, SurfaceOp::Append)
                .unwrap();
            let value = json!({
                "message": Message::assistant(
                    vec![ContentBlock::text(old_answer)],
                    "fake",
                    "fake-model",
                )
            });
            session
                .append_surface("assistant/message", value, SurfaceOp::Append)
                .unwrap();
        }
        agent.followup(Message::user("n".repeat(8_000)));
        agent.run().await.unwrap();

        let derived = agent.session().derive_messages();
        let head = derived.first().expect("system head");
        assert_eq!(head.role(), "system");
        assert!(head.text("\n").contains("- m1: fresh"));
        assert_eq!(
            derived
                .iter()
                .filter(|message| message.role() == "system")
                .count(),
            1
        );

        let archives = archives.lock().unwrap();
        assert_eq!(archives.len(), 1);
        assert!(archives[0].markdown.contains("old-question"));
        assert!(archives[0].markdown.contains("old-answer"));
        assert!(archives[0].markdown.contains("handoff summary"));
        assert_eq!(archives[0].metadata["source"], "compaction");
    }

    #[tokio::test]
    async fn a_mid_session_system_does_not_leave_the_old_history_in_the_request() {
        let (mut agent, events) = setup_with_window(
            "compact-mid-system",
            vec![text_response("handoff summary"), text_response("done")],
            false,
            10_000,
        );
        let old_user = "u".repeat(4_000);
        let old_answer = "a".repeat(4_000);
        {
            let session = agent.session_mut();
            let value = json!({ "message": Message::system("You are a test.") });
            session
                .append_surface("system/message", value, SurfaceOp::Append)
                .unwrap();
            let value = serde_json::to_value(Message::user(old_user.clone())).unwrap();
            session
                .append_surface("user/message", value, SurfaceOp::Append)
                .unwrap();
            let value = json!({ "message": Message::system("mid session prompt") });
            session
                .append_surface("system/message", value, SurfaceOp::Append)
                .unwrap();
            let value = json!({
                "message": Message::assistant(
                    vec![ContentBlock::text(old_answer.clone())],
                    "fake",
                    "fake-model",
                )
            });
            session
                .append_surface("assistant/message", value, SurfaceOp::Append)
                .unwrap();
        }
        agent.followup(Message::user("n".repeat(8_000)));
        agent.run().await.unwrap();

        let derived = agent.session().derive_messages();
        // Head prompt, checkpoint, the retained user turn, and the reply.
        assert_eq!(derived.len(), 4);
        assert_eq!(derived[0].role(), "system");
        assert_eq!(derived[1].source().kind, "compact-checkpoint");
        assert_eq!(derived[2].role(), "user");
        assert_eq!(derived[3].text(""), "done");
        assert!(derived.iter().all(|message| {
            message.text("") != old_user
                && message.text("") != old_answer
                && message.text("") != "mid session prompt"
        }));

        let settled = events.lock().unwrap();
        assert!(settled.iter().any(
            |event| matches!(event, AgentEvent::CompactionEnd { shadowed, .. } if *shadowed > 1)
        ));
    }

    #[tokio::test]
    async fn a_context_overflow_compacts_and_retries_the_step() {
        struct OverflowAdapter {
            calls: Mutex<u32>,
        }
        #[async_trait]
        impl LlmAdapter for OverflowAdapter {
            fn api(&self) -> &'static str {
                "overflow-fake"
            }
            async fn stream(
                &self,
                _route: &ProviderRoute,
                _profile: &ModelProfile,
                _options: GenerateOptions,
            ) -> Result<crate::llm::LlmStream, LlmError> {
                let mut calls = self.calls.lock().unwrap();
                *calls += 1;
                if *calls == 1 {
                    return Err(LlmError::code(
                        codes::CONTEXT_WINDOW_EXCEEDED,
                        "maximum context length exceeded",
                    ));
                }
                if *calls == 2 {
                    return Ok(Box::pin(stream::iter(
                        text_response("overflow summary").into_iter().map(Ok),
                    )));
                }
                Ok(Box::pin(stream::iter(
                    text_response("recovered").into_iter().map(Ok),
                )))
            }
        }

        let root = std::env::temp_dir().join(format!(
            "xgrass-agent-overflow-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let config = SessionStoreConfig::new(root.join("sessions"));
        let session = Session::create(config, SessionHeader::new("s1", None)).unwrap();
        let mut runtime = LlmRuntime::new();
        runtime.register(Arc::new(OverflowAdapter {
            calls: Mutex::new(0),
        }));
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink_events = events.clone();
        let sink: EventSink = Arc::new(move |event| {
            sink_events.lock().unwrap().push(event);
        });
        let mut agent = AgentLoop::new(
            session,
            Arc::new(runtime),
            ProviderRoute {
                id: "overflow-fake".into(),
                api: "overflow-fake".into(),
                base_url: "http://localhost".into(),
                ..Default::default()
            },
            ModelProfile {
                id: "fake-model".into(),
                context_window: Some(100_000),
                ..Default::default()
            },
            ToolPipeline::new(),
            Arc::new(StdHostFs::new(&root)),
            Arc::new(StdHostShell::default()),
            "You are a test.",
            sink,
        );
        {
            let session = agent.session_mut();
            let value = json!({ "message": Message::system("You are a test.") });
            session
                .append_surface("system/message", value, SurfaceOp::Append)
                .unwrap();
            let old_user = "u".repeat(4_000);
            let value = serde_json::to_value(Message::user(old_user)).unwrap();
            session
                .append_surface("user/message", value, SurfaceOp::Append)
                .unwrap();
            let value = json!({
                "message": Message::assistant(
                    vec![ContentBlock::text("a".repeat(4_000))],
                    "overflow-fake",
                    "fake-model",
                )
            });
            session
                .append_surface("assistant/message", value, SurfaceOp::Append)
                .unwrap();
        }
        agent.followup(Message::user("recover me"));
        agent.run().await.unwrap();

        let derived = agent.session().derive_messages();
        assert_eq!(
            derived.last().map(|message| message.text("")),
            Some("recovered".into())
        );
        assert!(derived
            .iter()
            .any(|message| message.source().kind == "compact-checkpoint"));
        assert!(agent
            .session()
            .events()
            .iter()
            .any(|event| event.kind == "compaction/summary"));
    }

    #[tokio::test]
    async fn steering_continues_the_same_turn() {
        let (mut agent, _events) = setup(
            "steer",
            vec![text_response("one"), text_response("two")],
            false,
        );
        agent.followup(Message::user("start"));
        agent.steer(Message::user("also"));
        agent.run().await.unwrap();
        let turns = agent
            .session()
            .events()
            .iter()
            .filter(|event| event.kind == "turn/start")
            .count();
        let steps = agent
            .session()
            .events()
            .iter()
            .filter(|event| event.kind == "step/start")
            .count();
        assert_eq!(turns, 1);
        assert_eq!(steps, 2);
    }

    struct FlipTool {
        active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    #[async_trait]
    impl Tool for FlipTool {
        fn schema(&self) -> ToolSchema {
            ToolSchema::new(
                "flip",
                "Activate the late tool",
                serde_json::json!({ "type": "object", "properties": {} }),
            )
        }

        async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
            self.active.store(true, std::sync::atomic::Ordering::SeqCst);
            ToolOutcome::success("flipped")
        }
    }

    struct LateTool;

    #[async_trait]
    impl Tool for LateTool {
        fn schema(&self) -> ToolSchema {
            ToolSchema::new(
                "late",
                "Appears after the first step",
                serde_json::json!({ "type": "object", "properties": {} }),
            )
        }

        async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
            ToolOutcome::success("late")
        }
    }

    struct LateGate {
        active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    impl crate::tool::DynamicTools for LateGate {
        fn tools(&self) -> Vec<Arc<dyn Tool>> {
            if self.active.load(std::sync::atomic::Ordering::SeqCst) {
                vec![Arc::new(LateTool)]
            } else {
                Vec::new()
            }
        }
    }

    #[tokio::test]
    async fn dynamically_added_tools_log_a_tool_addition_developer_message() {
        let active = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let root = std::env::temp_dir().join(format!(
            "xgrass-agent-dynamic-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let config = SessionStoreConfig::new(root.join("sessions"));
        let session = Session::create(config, SessionHeader::new("s1", None)).unwrap();
        let mut runtime = LlmRuntime::new();
        runtime.register(Arc::new(FakeAdapter {
            responses: Mutex::new(vec![
                tool_response("c1", "flip", "{}"),
                text_response("done"),
            ]),
        }));
        let mut pipeline = ToolPipeline::new();
        pipeline.register(Arc::new(FlipTool {
            active: active.clone(),
        }));
        pipeline.add_dynamic(Arc::new(LateGate {
            active: active.clone(),
        }));
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink_events = events.clone();
        let sink: EventSink = Arc::new(move |event| {
            sink_events.lock().unwrap().push(event);
        });
        let mut agent = AgentLoop::new(
            session,
            Arc::new(runtime),
            ProviderRoute {
                id: "fake".into(),
                api: "fake".into(),
                base_url: "http://localhost".into(),
                ..Default::default()
            },
            ModelProfile {
                id: "fake-model".into(),
                context_window: Some(1000),
                ..Default::default()
            },
            pipeline,
            Arc::new(StdHostFs::new(&root)),
            Arc::new(StdHostShell::default()),
            "You are a test.",
            sink,
        );
        agent.followup(Message::user("go"));
        agent.run().await.unwrap();
        let addition = agent
            .session()
            .events()
            .iter()
            .find(|event| {
                event.kind == "developer/message"
                    && event.data["message"]["content"][0]["type"] == "tool-addition"
            })
            .expect("tool-addition developer message");
        assert_eq!(addition.data["message"]["content"][0]["toolName"], "late");
        let last_header = agent
            .session()
            .events()
            .iter()
            .filter(|event| event.kind == "request/header")
            .last()
            .unwrap();
        assert!(last_header.data["header"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "late"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn workspace_changes_are_logged_only_for_turns_that_changed_files() {
        let root = std::env::temp_dir().join(format!(
            "xgrass-agent-ws-changes-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let config = SessionStoreConfig::new(root.join("sessions"));
        let session = Session::create(config, SessionHeader::new("s1", None)).unwrap();
        let mut runtime = LlmRuntime::new();
        runtime.register(Arc::new(FakeAdapter {
            responses: Mutex::new(vec![
                tool_response(
                    "call-1",
                    "write",
                    r#"{"file_path":"note.txt","content":"one\ntwo"}"#,
                ),
                text_response("done"),
                text_response("nothing else"),
            ]),
        }));
        let recorder = Arc::new(crate::workspace_changes::TurnRecorder::new(&root, None));
        let mut pipeline = ToolPipeline::new();
        pipeline.register(Arc::new(crate::tools::fs::WriteTool));
        pipeline.add_gate(Arc::new(crate::workspace_changes::WorkspaceChangesGate::new(
            recorder.clone(),
        )));
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink_events = events.clone();
        let sink: EventSink = Arc::new(move |event| {
            sink_events.lock().unwrap().push(event);
        });
        let mut agent = AgentLoop::new(
            session,
            Arc::new(runtime),
            ProviderRoute {
                id: "fake".into(),
                api: "fake".into(),
                base_url: "http://localhost".into(),
                ..Default::default()
            },
            ModelProfile {
                id: "fake-model".into(),
                context_window: Some(1000),
                ..Default::default()
            },
            pipeline,
            Arc::new(StdHostFs::new(&root)),
            Arc::new(StdHostShell::default()),
            "You are a test.",
            sink,
        );
        agent.set_workspace_changes(recorder);
        agent.followup(Message::user("write a file"));
        agent.followup(Message::user("say nothing"));
        agent.run().await.unwrap();
        let changes: Vec<&Value> = agent
            .session()
            .events()
            .iter()
            .filter(|event| event.kind == "workspace/changes")
            .map(|event| &event.data)
            .collect();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0]["files"][0]["path"], "note.txt");
        assert_eq!(changes[0]["files"][0]["added"], 2);
        assert_eq!(changes[0]["added"], 2);
        let emitted = events
            .lock()
            .unwrap()
            .iter()
            .filter(|event| matches!(event, AgentEvent::WorkspaceChanges { .. }))
            .count();
        assert_eq!(emitted, 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_second_followup_opens_a_new_turn() {
        let (mut agent, _events) = setup(
            "followup",
            vec![text_response("one"), text_response("two")],
            false,
        );
        agent.followup(Message::user("first"));
        agent.run().await.unwrap();
        agent.followup(Message::user("second"));
        agent.run().await.unwrap();
        let turns = agent
            .session()
            .events()
            .iter()
            .filter(|event| event.kind == "turn/start")
            .count();
        assert_eq!(turns, 2);
    }
}
