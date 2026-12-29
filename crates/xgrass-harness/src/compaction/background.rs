//! Background compaction job payloads and pure/async computation.
//!
//! The core scheduler owns queues, job ids and single-writer notifications;
//! this module executes one job against a read-only committed snapshot and
//! returns a prepared result the live writer can validate and apply.

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use crate::llm::{
    codes, LlmRuntime, Message, ModelProfile, ProviderRoute, ToolHistory, ToolSchema,
};
use crate::session::SessionStoreConfig;

use super::forget::{plan_forgetting, ForgetHints, ForgetPlan, ForgetPolicy, ForgetTrigger};
use super::region::{self, Range};
use super::route::{self, SummaryRoute};
use super::snapshot::SessionSnapshot;
use super::spec::resolve_compact_spec;
use super::summarizer;

/// Request from the main agent loop to consider an automatic pass at a request
/// boundary. Only a cheap measurement happens on the chat task itself.
#[derive(Clone)]
pub struct AutoForgetRequest {
    pub session_id: String,
    pub store: SessionStoreConfig,
    pub cwd: Option<String>,
    pub boundary_seq: u64,
    pub now_ms: i64,
    /// Idle branch is checked only at the first step of a turn.
    pub allow_idle: bool,
    /// A local archive already landed in this human turn.
    pub local_archive_done: bool,
    pub billed_input: Option<u64>,
    pub system_prompt: String,
    pub tools: Vec<ToolSchema>,
    pub tool_history: Option<ToolHistory>,
    pub llm: Arc<LlmRuntime>,
    pub route: ProviderRoute,
    pub profile: ModelProfile,
    pub summary_resolver: Option<super::route::SummaryRouteResolver>,
    pub policy: ForgetPolicy,
    pub hints: ForgetHints,
}

/// Request for one manual `/compact` job.
#[derive(Clone)]
pub struct ManualCompactRequest {
    pub session_id: String,
    pub store: SessionStoreConfig,
    pub cwd: Option<String>,
    pub boundary_seq: u64,
    pub system_prompt: String,
    pub tools: Vec<ToolSchema>,
    pub tool_history: Option<ToolHistory>,
    pub llm: Arc<LlmRuntime>,
    pub route: ProviderRoute,
    pub profile: ModelProfile,
    pub summary_resolver: Option<super::route::SummaryRouteResolver>,
}

/// Prepared result waiting for the single session writer.
pub enum ReadyCompaction {
    /// Local prune / rolling-index fold computed from a snapshot.
    Local {
        job_id: Option<String>,
        session_id: String,
        source: String,
        plan: ForgetPlan,
        before_tokens: u64,
        after_tokens: u64,
    },
    /// Model-written checkpoint; the writer builds the final message against
    /// the live session so `compactedCount` stays accurate.
    Model {
        job_id: Option<String>,
        session_id: String,
        source: String,
        compaction_id: String,
        range: Range,
        summary: String,
        provider: String,
        model: String,
        headroom_tokens: u64,
        before_tokens: u64,
        after_tokens: u64,
    },
}

impl ReadyCompaction {
    pub fn job_id(&self) -> Option<&str> {
        match self {
            Self::Local { job_id, .. } | Self::Model { job_id, .. } => job_id.as_deref(),
        }
    }

    pub fn session_id(&self) -> &str {
        match self {
            Self::Local { session_id, .. } | Self::Model { session_id, .. } => session_id,
        }
    }

    pub fn source(&self) -> &str {
        match self {
            Self::Local { source, .. } | Self::Model { source, .. } => source,
        }
    }

    pub fn set_job_id(&mut self, id: &str) {
        match self {
            Self::Local { job_id, .. } | Self::Model { job_id, .. } => {
                *job_id = Some(id.to_string());
            }
        }
    }

    pub fn trigger(&self) -> &'static str {
        match self {
            Self::Local { plan, .. } => plan.trigger.as_str(),
            Self::Model { source, .. } if source.contains("pressure") => "pressure",
            Self::Model { .. } => "manual",
        }
    }

    /// Checkpoint text the transcript fold should show once this result lands.
    pub fn summary_text(&self) -> &str {
        match self {
            Self::Local { plan, .. } => plan
                .archive
                .as_ref()
                .map(|archive| archive.index.text.as_str())
                .unwrap_or(""),
            Self::Model { summary, .. } => summary.as_str(),
        }
    }
}

/// Outcome of one background computation.
pub enum JobProduct {
    Ready(ReadyCompaction),
    NoHistory,
    Noop,
    Failed(String),
    Cancelled,
}

/// Foreground-facing hook the core scheduler implements.
pub trait BackgroundCompaction: Send + Sync {
    /// Non-blocking poll of results ready for this session.
    fn take_ready(&self, session_id: &str) -> Vec<ReadyCompaction>;
    /// Submit (or merge with) an automatic pass for this boundary.
    fn request_auto(&self, request: AutoForgetRequest);
    /// Report that a ready result was committed to the live session.
    fn mark_applied(
        &self,
        job_id: Option<&str>,
        session_id: &str,
        source: &str,
        shadowed: usize,
        pruned: usize,
        strategy: &str,
        before_tokens: u64,
        after_tokens: u64,
        summary: &str,
    );
    /// Report that a ready result could no longer be applied safely.
    fn mark_rejected(&self, job_id: Option<&str>, session_id: &str, reason: &str);
}

fn summary_target(
    snapshot: &SessionSnapshot,
    resolver: &Option<super::route::SummaryRouteResolver>,
    route: &ProviderRoute,
    profile: &ModelProfile,
) -> SummaryRoute {
    if let Some(resolver) = resolver {
        if let Some(answered) = route::answered_route_parts(&snapshot.events) {
            if let Some(target) = resolver(&answered.provider, &answered.model) {
                return target;
            }
        }
    }
    SummaryRoute {
        route: route.clone(),
        profile: profile.clone(),
    }
}

fn pressure_measurement(
    snapshot: &SessionSnapshot,
    system_prompt: &str,
    tools: &[ToolSchema],
    billed_input: Option<u64>,
) -> (region::Measurement, u64) {
    let measurement = snapshot.measure(system_prompt, tools);
    let total = billed_input
        .map(|billed| billed.max(measurement.total_tokens))
        .unwrap_or(measurement.total_tokens);
    (measurement, total)
}

/// Execute one automatic pass: local forgetting first; if still under pressure
/// (or local already landed this turn), one model-written pressure summary.
pub async fn compute_auto(request: AutoForgetRequest, cancel: CancellationToken) -> JobProduct {
    if cancel.is_cancelled() {
        return JobProduct::Cancelled;
    }
    let store = request.store.clone();
    let cwd = request.cwd.clone();
    let session_id = request.session_id.clone();
    let system_prompt = request.system_prompt.clone();
    let tools = request.tools.clone();
    let billed = request.billed_input;
    let allow_idle = request.allow_idle;
    let local_done = request.local_archive_done;
    let now_ms = request.now_ms;
    let policy = request.policy.clone();
    let hints = request.hints.clone();
    let profile = request.profile.clone();
    let planned = tokio::task::spawn_blocking(move || {
        let snapshot = match SessionSnapshot::load(&store, cwd.as_deref(), &session_id) {
            Ok(snapshot) => snapshot,
            Err(crate::session::SessionError::NotFound(_)) => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let spec = profile
            .context_window
            .map(|window| resolve_compact_spec(window, profile.max_tokens));
        let (measurement, total) = pressure_measurement(&snapshot, &system_prompt, &tools, billed);
        let plan = match spec {
            Some(spec) => {
                let mut policy = policy;
                if !allow_idle {
                    policy.idle_after_ms = i64::MAX;
                }
                if local_done {
                    None
                } else {
                    plan_forgetting(
                        &snapshot,
                        &system_prompt,
                        &tools,
                        Some(&spec),
                        &policy,
                        now_ms,
                        billed,
                        &hints,
                    )
                }
            }
            None => {
                if allow_idle && !local_done {
                    plan_forgetting(
                        &snapshot,
                        &system_prompt,
                        &tools,
                        None,
                        &policy,
                        now_ms,
                        None,
                        &hints,
                    )
                } else {
                    None
                }
            }
        };
        Ok::<_, String>(Some((snapshot, plan, spec, measurement, total)))
    })
    .await;
    let (snapshot, plan, spec, measurement, total) = match planned {
        Ok(Ok(Some(value))) => value,
        Ok(Ok(None)) => return JobProduct::Noop,
        Ok(Err(error)) => return JobProduct::Failed(error),
        Err(error) => return JobProduct::Failed(format!("compaction snapshot task: {error}")),
    };
    if cancel.is_cancelled() {
        return JobProduct::Cancelled;
    }
    if let Some(plan) = plan {
        if plan.archive.is_some() || !plan.pruned.is_empty() {
            let source = match plan.trigger {
                ForgetTrigger::Idle => "auto-idle",
                ForgetTrigger::Pressure => "auto-pressure",
            };
            return JobProduct::Ready(ReadyCompaction::Local {
                job_id: None,
                session_id: request.session_id,
                source: source.into(),
                before_tokens: plan.before_tokens,
                after_tokens: plan.after_tokens,
                plan,
            });
        }
    }
    // No local work: consider one model-written pressure summary.
    let Some(spec) = spec else {
        return JobProduct::Noop;
    };
    if total < spec.threshold_tokens {
        return JobProduct::Noop;
    }
    let Some(range) = snapshot.select_compactable_range(&measurement, spec.retain_tokens) else {
        return JobProduct::Noop;
    };
    if !region::pressure_fold_worthwhile(&measurement, &spec, Some(&range)) {
        return JobProduct::Noop;
    }
    let messages = snapshot.replay_range_input(&range, &request.system_prompt);
    let target = summary_target(
        &snapshot,
        &request.summary_resolver,
        &request.route,
        &request.profile,
    );
    let compaction_id = uuid::Uuid::new_v4().to_string();
    let summary = match summarizer::summarize(
        &request.llm,
        &target.route,
        &target.profile,
        messages,
        &request.tools,
        request.tool_history.clone(),
        cancel.clone(),
        request.session_id.clone(),
        spec.headroom_tokens,
    )
    .await
    {
        Ok(summary) => summary,
        Err(error) if error.code_str() == codes::ABORTED => return JobProduct::Cancelled,
        Err(error) => return JobProduct::Failed(error.to_string()),
    };
    if cancel.is_cancelled() {
        return JobProduct::Cancelled;
    }
    // Validate the prepared message is smaller than the span before handing
    // it to the writer.
    let probe = SessionSnapshotProbe(&snapshot);
    let preview = probe.snapshot_checkpoint_commit(
        range.clone(),
        compaction_id.clone(),
        summary.clone(),
        &target.route.id,
        &target.profile.id,
        spec.headroom_tokens,
    );
    let estimate = crate::llm::estimate::estimate_message(&preview.message);
    if estimate >= range.shadowed_tokens {
        return JobProduct::Failed(
            "COMPACTION_NOT_SMALLER: summary is not smaller than the shadowed content".into(),
        );
    }
    let after_tokens = measurement
        .total_tokens
        .saturating_sub(range.shadowed_tokens)
        .saturating_add(estimate);
    JobProduct::Ready(ReadyCompaction::Model {
        job_id: None,
        session_id: request.session_id,
        source: "auto-pressure".into(),
        compaction_id,
        range,
        summary,
        provider: target.route.id,
        model: target.profile.id,
        headroom_tokens: spec.headroom_tokens,
        before_tokens: total,
        after_tokens,
    })
}

/// Helper trait object adapter only used to compute `compactedCount` from a
/// snapshot; the actual commit happens on the live session.
struct SessionSnapshotProbe<'a>(&'a SessionSnapshot);

impl<'a> std::ops::Deref for SessionSnapshotProbe<'a> {
    type Target = SessionSnapshot;
    fn deref(&self) -> &Self::Target {
        self.0
    }
}

// `model_checkpoint_commit` needs a `Session` only for compactedCount. Provide
// an equivalent snapshot-based constructor to avoid requiring a write lease.
trait SnapshotCheckpointExt {
    fn snapshot_checkpoint_commit(
        &self,
        range: Range,
        compaction_id: String,
        summary: String,
        provider: &str,
        model: &str,
        headroom_tokens: u64,
    ) -> super::engine::CheckpointCommit;
}

impl SnapshotCheckpointExt for SessionSnapshotProbe<'_> {
    fn snapshot_checkpoint_commit(
        &self,
        range: Range,
        compaction_id: String,
        summary: String,
        provider: &str,
        model: &str,
        headroom_tokens: u64,
    ) -> super::engine::CheckpointCommit {
        // Mirror `model_checkpoint_commit` using snapshot events.
        let mut compacted_count = range.shadowed.len();
        for seq in &range.shadowed {
            if let Some(event) = self.0.event(*seq) {
                if let Some(Message::User { source, .. }) = region::event_message(event) {
                    if source.kind == "compact-checkpoint" {
                        let prior = source
                            .extra
                            .get("compactedCount")
                            .and_then(serde_json::Value::as_u64)
                            .unwrap_or(1) as usize;
                        compacted_count = compacted_count.saturating_sub(1).saturating_add(prior);
                    }
                }
            }
        }
        let mut source = crate::llm::MessageSource::kind("compact-checkpoint");
        source
            .extra
            .insert("compactedCount".into(), serde_json::json!(compacted_count));
        source
            .extra
            .insert("compactionId".into(), serde_json::json!(compaction_id));
        source
            .extra
            .insert("strategy".into(), serde_json::json!("model-summary"));
        let message = Message::injected(source, summarizer::frame_summary(&summary));
        super::engine::CheckpointCommit {
            event_data: serde_json::json!({
                "compactionId": compaction_id,
                "summary": summary,
                "shadowedRange": { "start": range.start, "end": range.end },
                "shadowedSeqs": range.shadowed,
                "shadowedTokenCount": range.shadowed_tokens,
                "provider": provider,
                "model": model,
                "maxTokens": headroom_tokens,
                "strategy": "model-summary",
            }),
            event_kind: "compaction/summary".into(),
            compaction_id,
            turn: 0,
            step: 0,
            range,
            strategy: "model-summary".into(),
            summary,
            message,
        }
    }
}

/// Execute one manual `/compact` job with the original summary model.
pub async fn compute_manual(
    request: ManualCompactRequest,
    cancel: CancellationToken,
) -> JobProduct {
    if cancel.is_cancelled() {
        return JobProduct::Cancelled;
    }
    let store = request.store.clone();
    let cwd = request.cwd.clone();
    let session_id = request.session_id.clone();
    let system_prompt = request.system_prompt.clone();
    let tools = request.tools.clone();
    let loaded = tokio::task::spawn_blocking(move || {
        let snapshot = match SessionSnapshot::load(&store, cwd.as_deref(), &session_id) {
            Ok(snapshot) => snapshot,
            Err(crate::session::SessionError::NotFound(_)) => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let measurement = snapshot.measure(&system_prompt, &tools);
        let range = snapshot.select_manual_range(&measurement);
        Ok::<_, String>(Some((snapshot, measurement, range)))
    })
    .await;
    let loaded = match loaded {
        Ok(Ok(Some(value))) => value,
        Ok(Ok(None)) => return JobProduct::NoHistory,
        Ok(Err(error)) => return JobProduct::Failed(error),
        Err(error) => {
            return JobProduct::Failed(format!("manual compaction snapshot task: {error}"))
        }
    };
    let (snapshot, measurement, range) = loaded;
    let Some(range) = range else {
        return JobProduct::NoHistory;
    };
    let Some(window) = request.profile.context_window else {
        return JobProduct::NoHistory;
    };
    if cancel.is_cancelled() {
        return JobProduct::Cancelled;
    }
    let spec = resolve_compact_spec(window, request.profile.max_tokens);
    let messages = snapshot.replay_range_input(&range, &request.system_prompt);
    let target = summary_target(
        &snapshot,
        &request.summary_resolver,
        &request.route,
        &request.profile,
    );
    let compaction_id = uuid::Uuid::new_v4().to_string();
    let summary = match summarizer::summarize(
        &request.llm,
        &target.route,
        &target.profile,
        messages,
        &request.tools,
        request.tool_history.clone(),
        cancel.clone(),
        request.session_id.clone(),
        spec.headroom_tokens,
    )
    .await
    {
        Ok(summary) => summary,
        Err(error) if error.code_str() == codes::ABORTED => return JobProduct::Cancelled,
        Err(error) => return JobProduct::Failed(error.to_string()),
    };
    if cancel.is_cancelled() {
        return JobProduct::Cancelled;
    }
    let after_tokens = measurement
        .total_tokens
        .saturating_sub(range.shadowed_tokens)
        .saturating_add(estimate_text_tokens(&summary));
    JobProduct::Ready(ReadyCompaction::Model {
        job_id: None,
        session_id: request.session_id,
        source: "manual".into(),
        compaction_id,
        range,
        summary,
        provider: target.route.id,
        model: target.profile.id,
        headroom_tokens: spec.headroom_tokens,
        before_tokens: measurement.total_tokens,
        after_tokens,
    })
}

fn estimate_text_tokens(summary: &str) -> u64 {
    crate::llm::estimate::estimate_message(&Message::injected(
        crate::llm::MessageSource::kind("compact-checkpoint"),
        summarizer::frame_summary(summary),
    ))
}
