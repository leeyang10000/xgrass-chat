//! Orchestration: measure, prune, select, summarize, and replace one balanced
//! surface span with a checkpoint user message.

use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::llm::estimate::estimate_message;
use crate::llm::{
    ContentBlock, LlmError, LlmRuntime, Message, MessageSource, ModelProfile, ProviderRoute,
    ToolHistory, ToolSchema,
};
use crate::session::{AppendOptions, Session, SurfaceOp};

use super::pruner;
use super::region::{self, Measurement, Range};
use super::route::{self, SummaryRoute, SummaryRouteResolver};
use super::spec::CompactSpec;
use super::summarizer;

/// Result of one successful checkpoint replacement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompactionOutcome {
    /// Surface nodes replaced by the checkpoint.
    pub shadowed: usize,
    /// The model-written summary body.
    pub summary: String,
    /// Identity written to the matching `compaction/summary` event.
    pub compaction_id: String,
    /// Events folded into the checkpoint, in log order.
    pub shadowed_seqs: Vec<u64>,
    /// `model-summary` or `local-index-v1`.
    pub strategy: String,
}

/// One verified checkpoint ready to be written by the single session writer.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckpointCommit {
    pub compaction_id: String,
    pub turn: u64,
    pub step: u64,
    pub range: Range,
    pub strategy: String,
    pub summary: String,
    pub message: Message,
    pub event_kind: String,
    pub event_data: Value,
}

/// Validate and write one prepared checkpoint (model summary or local index).
/// The only mutation is the final `SurfaceOp::Replace`; failures before it
/// leave the live surface untouched.
pub fn apply_checkpoint(
    session: &mut Session,
    commit: &CheckpointCommit,
) -> Result<CompactionOutcome, LlmError> {
    if commit.range.shadowed.is_empty() {
        return Err(LlmError::code(
            "COMPACTION_EMPTY_RANGE",
            "checkpoint has no shadowed events",
        ));
    }
    // Every shadowed event must still appear as one contiguous run in the
    // current surface. Appended tail events are fine; rewritten/replaced
    // earlier spans are stale and must be dropped instead of overwriting.
    let start_pos = session
        .surface()
        .iter()
        .position(|seq| *seq == commit.range.start)
        .ok_or_else(|| {
            LlmError::code(
                "COMPACTION_STALE",
                "checkpoint range start is no longer on the surface",
            )
        })?;
    let end_pos = start_pos + commit.range.shadowed.len();
    if end_pos > session.surface().len()
        || session.surface()[start_pos..end_pos] != commit.range.shadowed[..]
    {
        return Err(LlmError::code(
            "COMPACTION_STALE",
            "checkpoint range no longer matches the live surface",
        ));
    }
    if !region::balanced_before(session, commit.range.start)
        || !region::balanced_after(session, commit.range.end)
    {
        return Err(LlmError::code(
            "COMPACTION_UNBALANCED",
            "checkpoint range would split a tool call/result pair",
        ));
    }
    let estimate = estimate_message(&commit.message);
    if estimate >= commit.range.shadowed_tokens {
        return Err(LlmError::code(
            "COMPACTION_NOT_SMALLER",
            format!(
                "summary is not smaller than the shadowed content ({estimate} >= {} estimated tokens)",
                commit.range.shadowed_tokens
            ),
        ));
    }
    let start_seq = session
        .append(
            "compaction/start",
            json!({
                "compactionId": commit.compaction_id,
                "turn": commit.turn,
                "step": commit.step,
                "strategy": commit.strategy,
            }),
            AppendOptions::default(),
        )
        .map_err(compaction_io)?;
    let event_seq = session
        .append(
            commit.event_kind.clone(),
            commit.event_data.clone(),
            AppendOptions::default(),
        )
        .map_err(compaction_io)?;
    let mut cites = Vec::with_capacity(commit.range.shadowed.len() + 2);
    cites.push(start_seq);
    cites.push(event_seq);
    cites.extend(commit.range.shadowed.iter().copied());
    let value = serde_json::to_value(&commit.message)
        .map_err(|error| LlmError::code("COMPACTION_SERIALIZE", error.to_string()))?;
    session
        .append(
            "user/message",
            value,
            AppendOptions {
                surface: Some(SurfaceOp::Replace {
                    start_seq: commit.range.start,
                    end_seq: commit.range.end,
                }),
                source_event_seqs: Some(cites),
                ..Default::default()
            },
        )
        .map_err(compaction_io)?;
    session
        .append(
            "compaction/end",
            json!({ "compactionId": commit.compaction_id }),
            AppendOptions::default(),
        )
        .map_err(compaction_io)?;
    Ok(CompactionOutcome {
        shadowed: commit.range.shadowed.len(),
        summary: commit.summary.clone(),
        compaction_id: commit.compaction_id.clone(),
        shadowed_seqs: commit.range.shadowed.clone(),
        strategy: commit.strategy.clone(),
    })
}

/// Build the commit envelope for one model-written summary.
pub fn model_checkpoint_commit(
    session: &Session,
    range: Range,
    compaction_id: String,
    summary: String,
    route_id: &str,
    model_id: &str,
    headroom_tokens: u64,
) -> CheckpointCommit {
    let mut compacted_count = range.shadowed.len();
    for seq in &range.shadowed {
        let Some(event) = session.events().get(*seq as usize) else {
            continue;
        };
        let Some(Message::User { source, .. }) = region::event_message(event) else {
            continue;
        };
        if source.kind != "compact-checkpoint" {
            continue;
        }
        let prior = source
            .extra
            .get("compactedCount")
            .and_then(Value::as_u64)
            .unwrap_or(1) as usize;
        compacted_count = compacted_count.saturating_sub(1).saturating_add(prior);
    }
    let mut source = MessageSource::kind("compact-checkpoint");
    source
        .extra
        .insert("compactedCount".into(), json!(compacted_count));
    source
        .extra
        .insert("compactionId".into(), json!(compaction_id));
    source
        .extra
        .insert("strategy".into(), json!("model-summary"));
    let message = Message::injected(source, summarizer::frame_summary(&summary));
    CheckpointCommit {
        event_data: json!({
            "compactionId": compaction_id,
            "summary": summary,
            "shadowedRange": { "start": range.start, "end": range.end },
            "shadowedSeqs": range.shadowed,
            "shadowedTokenCount": range.shadowed_tokens,
            "provider": route_id,
            "model": model_id,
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

/// Owns the mutable session for one compaction pass.
pub struct CompactionEngine<'a> {
    session: &'a mut Session,
    runtime: &'a LlmRuntime,
    route: &'a ProviderRoute,
    profile: &'a ModelProfile,
    system_prompt: String,
    tools: Vec<ToolSchema>,
    tool_history: Option<ToolHistory>,
    cancel: CancellationToken,
    session_id: String,
    turn: u64,
    step: u64,
    /// Rebuilds the route of the last model that actually answered.
    summary_resolver: Option<SummaryRouteResolver>,
}

impl<'a> CompactionEngine<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        session: &'a mut Session,
        runtime: &'a LlmRuntime,
        route: &'a ProviderRoute,
        profile: &'a ModelProfile,
        system_prompt: String,
        tools: Vec<ToolSchema>,
        tool_history: Option<ToolHistory>,
        cancel: CancellationToken,
        turn: u64,
        step: u64,
    ) -> Self {
        let session_id = session.id().to_string();
        Self {
            session,
            runtime,
            route,
            profile,
            system_prompt,
            tools,
            tool_history,
            cancel,
            session_id,
            turn,
            step,
            summary_resolver: None,
        }
    }

    /// Attach the resolver that rebuilds the last answered model's route.
    pub fn set_summary_route_resolver(&mut self, resolver: Option<SummaryRouteResolver>) {
        self.summary_resolver = resolver;
    }

    /// The route a summary call should use: the latest landed assistant route
    /// when it still resolves, otherwise the current route.
    fn summary_route(&self) -> SummaryRoute {
        if let Some(resolver) = &self.summary_resolver {
            if let Some(answered) = route::answered_route(self.session) {
                if let Some(target) = resolver(&answered.provider, &answered.model) {
                    return target;
                }
            }
        }
        SummaryRoute {
            route: self.route.clone(),
            profile: self.profile.clone(),
        }
    }

    /// Heuristic pressure of the current surface and request envelope.
    pub fn measure(&self) -> Measurement {
        region::measure(self.session, &self.system_prompt, &self.tools)
    }

    /// Compact for step-boundary pressure. Returns the last checkpoint written,
    /// or `None` when the request is already below the trigger.
    pub async fn run_pressure(
        &mut self,
        spec: &CompactSpec,
        billed_input: Option<u64>,
    ) -> Result<Option<CompactionOutcome>, LlmError> {
        let heuristic = self.measure().total_tokens;
        let total = billed_input
            .map(|billed| billed.max(heuristic))
            .unwrap_or(heuristic);
        if total < spec.threshold_tokens {
            return Ok(None);
        }

        // Land the model-free pass first; it may already put the request under
        // the trigger without an LLM call.
        pruner::prune_session(self.session).map_err(compaction_io)?;
        let mut measurement = self.measure();
        if measurement.total_tokens < spec.threshold_tokens {
            return Ok(None);
        }
        if !region::pressure_fold_worthwhile(&measurement, spec, None) {
            return Ok(None);
        }

        let mut last: Option<CompactionOutcome> = None;
        for _ in 0..=spec.compaction_retries {
            let Some(range) =
                region::select_compactable_range(self.session, &measurement, spec.retain_tokens)
            else {
                break;
            };
            if !region::pressure_fold_worthwhile(&measurement, spec, Some(&range)) {
                break;
            }
            last = Some(self.compact_range(range, spec).await?);
            measurement = self.measure();
            if measurement.total_tokens < spec.threshold_tokens {
                return Ok(last);
            }
        }
        Ok(last)
    }

    /// Force one balanced reduction after a provider-reported overflow. The
    /// retained tail is ignored, matching DSH's overflow recovery.
    pub async fn run_overflow(
        &mut self,
        spec: &CompactSpec,
    ) -> Result<Option<CompactionOutcome>, LlmError> {
        pruner::prune_session(self.session).map_err(compaction_io)?;
        let measurement = self.measure();
        let Some(range) = region::select_compactable_range(self.session, &measurement, 0) else {
            return Ok(None);
        };
        Ok(Some(self.compact_range(range, spec).await?))
    }

    /// Force one balanced reduction for the human `/compact` command. Unlike
    /// the pressure and overflow passes this never prunes; it keeps no verbatim
    /// tail (`retain = 0`) and only looks at the segment after the last
    /// checkpoint, matching DSH `compactNow` without re-folding older history.
    pub async fn run_manual(
        &mut self,
        spec: &CompactSpec,
    ) -> Result<Option<CompactionOutcome>, LlmError> {
        let measurement = self.measure();
        let Some(range) = region::select_manual_range(self.session, &measurement) else {
            return Ok(None);
        };
        Ok(Some(self.compact_range(range, spec).await?))
    }

    async fn compact_range(
        &mut self,
        range: Range,
        spec: &CompactSpec,
    ) -> Result<CompactionOutcome, LlmError> {
        let compaction_id = uuid::Uuid::new_v4().to_string();
        let messages = self.replay_input(&range);
        let target = self.summary_route();
        let summary = match summarizer::summarize(
            self.runtime,
            &target.route,
            &target.profile,
            messages,
            &self.tools,
            self.tool_history.clone(),
            self.cancel.clone(),
            self.session_id.clone(),
            spec.headroom_tokens,
        )
        .await
        {
            Ok(summary) => summary,
            Err(error) => return Err(error),
        };
        let mut commit = model_checkpoint_commit(
            self.session,
            range,
            compaction_id,
            summary,
            &target.route.id,
            &target.profile.id,
            spec.headroom_tokens,
        );
        commit.turn = self.turn;
        commit.step = self.step;
        apply_checkpoint(self.session, &commit)
    }

    /// Replay the logged system head, the shadowed span, and the summarization
    /// directive.
    fn replay_input(&self, range: &Range) -> Vec<Message> {
        let mut messages = Vec::new();
        // The logged system prompt can sit at the head or (on the first turn,
        // whose user message is admitted before the prompt is logged) at the
        // tail. Replay the first one so the summarizer keeps its instructions.
        let system_seq = self.session.surface().iter().copied().find(|seq| {
            self.session
                .events()
                .get(*seq as usize)
                .is_some_and(|event| event.kind == "system/message")
        });
        let mut included_system = false;
        if let Some(seq) = system_seq {
            if let Some(event) = self.session.events().get(seq as usize) {
                if let Some(message) = region::event_message(event) {
                    if message.role() == "system" {
                        messages.push(message);
                        included_system = true;
                    }
                }
            }
        }
        if !included_system && !self.system_prompt.trim().is_empty() {
            messages.push(Message::system(self.system_prompt.clone()));
        }
        for seq in &range.shadowed {
            if Some(*seq) == system_seq {
                continue;
            }
            let Some(event) = self.session.events().get(*seq as usize) else {
                continue;
            };
            if let Some(message) = region::event_message(event) {
                messages.push(message);
            }
        }
        messages.push(Message::injected(
            MessageSource::kind("compaction-instruction"),
            vec![ContentBlock::text(summarizer::COMPACTION_INSTRUCTION)],
        ));
        messages
    }
}

fn compaction_io(error: impl std::fmt::Display) -> LlmError {
    LlmError::code("COMPACTION_SESSION_IO", error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compaction::resolve_compact_spec;
    use crate::llm::{
        FinishReason, GenerateOptions, LlmAdapter, LlmStream, StreamChunk, TokenUsage,
    };
    use crate::session::{SessionHeader, SessionStoreConfig};
    use async_trait::async_trait;
    use futures::stream;
    use std::sync::{Arc, Mutex};

    type RecordedCalls = Arc<Mutex<Vec<(String, String, Option<String>)>>>;

    struct RecordingAdapter {
        calls: RecordedCalls,
        summary: String,
    }

    #[async_trait]
    impl LlmAdapter for RecordingAdapter {
        fn api(&self) -> &'static str {
            "recording"
        }

        async fn stream(
            &self,
            route: &ProviderRoute,
            profile: &ModelProfile,
            options: GenerateOptions,
        ) -> Result<LlmStream, LlmError> {
            self.calls.lock().unwrap().push((
                route.id.clone(),
                profile.id.clone(),
                options.purpose,
            ));
            let text = self.summary.clone();
            Ok(Box::pin(stream::iter(
                vec![
                    StreamChunk::BlockStart {
                        index: 0,
                        block_type: "text".into(),
                    },
                    StreamChunk::TextDelta {
                        index: 0,
                        text: text.clone(),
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
                .into_iter()
                .map(Ok),
            )))
        }
    }

    fn temp_session(name: &str) -> Session {
        let root = std::env::temp_dir().join(format!(
            "xgrass-compaction-engine-{name}-{}-{}",
            std::process::id(),
            crate::session::now_ms()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let config = SessionStoreConfig::new(root.join("sessions"));
        Session::create(config, SessionHeader::new("s1", None)).unwrap()
    }

    fn push(session: &mut Session, kind: &str, message: &Message) {
        let value = if kind == "user/message" {
            serde_json::to_value(message).unwrap()
        } else {
            json!({ "message": message })
        };
        session
            .append_surface(kind, value, SurfaceOp::Append)
            .unwrap();
    }

    fn route_pair(id: &str, model: &str) -> (ProviderRoute, ModelProfile) {
        (
            ProviderRoute {
                id: id.into(),
                api: "recording".into(),
                base_url: "http://localhost".into(),
                ..Default::default()
            },
            ModelProfile {
                id: model.into(),
                context_window: Some(10_000),
                max_tokens: Some(1_024),
                ..Default::default()
            },
        )
    }

    fn runtime(calls: RecordedCalls) -> LlmRuntime {
        let mut runtime = LlmRuntime::new();
        runtime.register(Arc::new(RecordingAdapter {
            calls,
            summary: "handoff summary".into(),
        }));
        runtime
    }

    fn spec() -> CompactSpec {
        resolve_compact_spec(10_000, Some(1_024))
    }

    async fn run(
        session: &mut Session,
        runtime: &LlmRuntime,
        route: &ProviderRoute,
        profile: &ModelProfile,
        resolver: Option<SummaryRouteResolver>,
        manual: bool,
    ) -> Result<Option<CompactionOutcome>, LlmError> {
        let mut engine = CompactionEngine::new(
            session,
            runtime,
            route,
            profile,
            "You are a test.".into(),
            Vec::new(),
            None,
            CancellationToken::new(),
            0,
            0,
        );
        engine.set_summary_route_resolver(resolver);
        if manual {
            engine.run_manual(&spec()).await
        } else {
            engine.run_overflow(&spec()).await
        }
    }

    #[tokio::test]
    async fn manual_compaction_without_history_is_a_noop() {
        let mut session = temp_session("manual-empty");
        let calls = Arc::new(Mutex::new(Vec::new()));
        let runtime = runtime(calls.clone());
        let (route, profile) = route_pair("current", "current-model");
        let outcome = run(&mut session, &runtime, &route, &profile, None, true)
            .await
            .unwrap();
        assert!(outcome.is_none());
        assert!(calls.lock().unwrap().is_empty());
        assert!(!session
            .events()
            .iter()
            .any(|event| event.kind == "compaction/start"));
    }

    #[tokio::test]
    async fn manual_compaction_replaces_an_old_span() {
        let mut session = temp_session("manual");
        push(&mut session, "system/message", &Message::system("prompt"));
        push(
            &mut session,
            "user/message",
            &Message::user("u".repeat(4_000)),
        );
        push(&mut session, "user/message", &Message::user("tail"));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let runtime = runtime(calls.clone());
        let (route, profile) = route_pair("current", "current-model");
        let outcome = run(&mut session, &runtime, &route, &profile, None, true)
            .await
            .unwrap()
            .expect("checkpoint");
        assert!(outcome.shadowed > 0);
        assert!(session
            .events()
            .iter()
            .any(|event| event.kind == "compaction/summary"));
        let derived = session.derive_messages();
        assert!(derived
            .iter()
            .any(|message| message.source().kind == "compact-checkpoint"));
        assert_eq!(derived.last().unwrap().text(""), "tail");
    }

    #[tokio::test]
    async fn manual_compaction_only_rewrites_the_segment_after_the_last_checkpoint() {
        let mut session = temp_session("manual-checkpoint");
        push(&mut session, "system/message", &Message::system("prompt"));
        push(
            &mut session,
            "user/message",
            &Message::user("u".repeat(4_000)),
        );
        push(&mut session, "user/message", &Message::user("tail"));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let runtime = runtime(calls.clone());
        let (route, profile) = route_pair("current", "current-model");
        run(&mut session, &runtime, &route, &profile, None, true)
            .await
            .unwrap()
            .expect("first checkpoint");
        let first_checkpoint_seq = session
            .events()
            .iter()
            .position(|event| {
                event.kind == "user/message"
                    && region::event_message(event)
                        .is_some_and(|message| message.source().kind == "compact-checkpoint")
            })
            .expect("first checkpoint node") as u64;

        // More turns land after the checkpoint, then the user compacts again.
        push(
            &mut session,
            "user/message",
            &Message::user("v".repeat(4_000)),
        );
        push(&mut session, "user/message", &Message::user("tail2"));
        run(&mut session, &runtime, &route, &profile, None, true)
            .await
            .unwrap()
            .expect("second checkpoint");

        // The second pass shadowed only the current segment: the old checkpoint
        // seq is not part of it, so it stays in the live surface verbatim.
        let summaries: Vec<_> = session
            .events()
            .iter()
            .filter(|event| event.kind == "compaction/summary")
            .collect();
        assert_eq!(summaries.len(), 2);
        let shadowed = summaries[1]
            .data
            .get("shadowedSeqs")
            .and_then(Value::as_array)
            .expect("shadowed seqs");
        assert!(!shadowed
            .iter()
            .any(|seq| seq.as_u64() == Some(first_checkpoint_seq)));

        let derived = session.derive_messages();
        let checkpoints: Vec<_> = derived
            .iter()
            .filter(|message| message.source().kind == "compact-checkpoint")
            .collect();
        assert_eq!(checkpoints.len(), 2);
        assert_eq!(derived.last().unwrap().text(""), "tail2");
    }

    #[tokio::test]
    async fn summarization_uses_the_answered_route() {
        let mut session = temp_session("answered");
        push(&mut session, "system/message", &Message::system("prompt"));
        push(
            &mut session,
            "user/message",
            &Message::user("u".repeat(4_000)),
        );
        push(
            &mut session,
            "assistant/message",
            &Message::assistant(vec![ContentBlock::text("old answer")], "old", "old-model"),
        );
        push(&mut session, "user/message", &Message::user("tail"));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let runtime = runtime(calls.clone());
        let (route, profile) = route_pair("current", "current-model");
        let (old_route, old_profile) = route_pair("old", "old-model");
        let resolver: SummaryRouteResolver = Arc::new(move |provider, model| {
            (provider == "old" && model == "old-model").then(|| SummaryRoute {
                route: old_route.clone(),
                profile: old_profile.clone(),
            })
        });
        run(
            &mut session,
            &runtime,
            &route,
            &profile,
            Some(resolver),
            false,
        )
        .await
        .unwrap()
        .expect("checkpoint");
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "old");
        assert_eq!(calls[0].1, "old-model");
        assert_eq!(calls[0].2.as_deref(), Some("compaction"));
    }

    #[tokio::test]
    async fn only_an_overflow_without_an_assistant_uses_the_current_route() {
        let mut session = temp_session("overflow");
        push(&mut session, "system/message", &Message::system("prompt"));
        push(
            &mut session,
            "user/message",
            &Message::user("u".repeat(4_000)),
        );
        push(&mut session, "user/message", &Message::user("tail"));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let runtime = runtime(calls.clone());
        let (route, profile) = route_pair("current", "current-model");
        let (old_route, old_profile) = route_pair("old", "old-model");
        let resolver: SummaryRouteResolver = Arc::new(move |_, _| {
            Some(SummaryRoute {
                route: old_route.clone(),
                profile: old_profile.clone(),
            })
        });
        run(
            &mut session,
            &runtime,
            &route,
            &profile,
            Some(resolver),
            false,
        )
        .await
        .unwrap()
        .expect("checkpoint");
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "current");
    }

    #[tokio::test]
    async fn an_unresolvable_answered_route_falls_back_to_the_current_route() {
        let mut session = temp_session("fallback");
        push(&mut session, "system/message", &Message::system("prompt"));
        push(
            &mut session,
            "user/message",
            &Message::user("u".repeat(4_000)),
        );
        push(
            &mut session,
            "assistant/message",
            &Message::assistant(
                vec![ContentBlock::text("old answer")],
                "deleted",
                "old-model",
            ),
        );
        push(&mut session, "user/message", &Message::user("tail"));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let runtime = runtime(calls.clone());
        let (route, profile) = route_pair("current", "current-model");
        let resolver: SummaryRouteResolver = Arc::new(|_, _| None);
        run(
            &mut session,
            &runtime,
            &route,
            &profile,
            Some(resolver),
            false,
        )
        .await
        .unwrap()
        .expect("checkpoint");
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "current");
    }
}
