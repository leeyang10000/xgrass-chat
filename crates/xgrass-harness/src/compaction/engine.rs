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
use super::spec::CompactSpec;
use super::summarizer;

/// Result of one successful checkpoint replacement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompactionOutcome {
    /// Surface nodes replaced by the checkpoint.
    pub shadowed: usize,
    /// The model-written summary body.
    pub summary: String,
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

        let mut last: Option<CompactionOutcome> = None;
        for _ in 0..=spec.compaction_retries {
            let Some(range) =
                region::select_compactable_range(self.session, &measurement, spec.retain_tokens)
            else {
                break;
            };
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

    async fn compact_range(
        &mut self,
        range: Range,
        spec: &CompactSpec,
    ) -> Result<CompactionOutcome, LlmError> {
        let compaction_id = uuid::Uuid::new_v4().to_string();
        // The start event is the lock: it lands before the auxiliary call so a
        // crash mid-summarization is an unmatched start, not a silent gap.
        let start_seq = self
            .session
            .append(
                "compaction/start",
                json!({
                    "compactionId": compaction_id,
                    "turn": self.turn,
                    "step": self.step,
                }),
                AppendOptions::default(),
            )
            .map_err(compaction_io)?;

        let messages = self.replay_input(&range);
        let summary = match summarizer::summarize(
            self.runtime,
            self.route,
            self.profile,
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
            Err(error) => {
                let _ = self.session.append(
                    "compaction/end",
                    json!({
                        "compactionId": compaction_id,
                        "error": error.to_string(),
                    }),
                    AppendOptions::default(),
                );
                return Err(error);
            }
        };

        let mut source = MessageSource::kind("compact-checkpoint");
        // A checkpoint shadowing an earlier checkpoint represents the earlier
        // count too, so the folded transcript row stays cumulative.
        let mut compacted_count = range.shadowed.len();
        for seq in &range.shadowed {
            let Some(event) = self.session.events().get(*seq as usize) else {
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
        source
            .extra
            .insert("compactedCount".into(), json!(compacted_count));
        source
            .extra
            .insert("compactionId".into(), json!(compaction_id));
        let checkpoint = Message::injected(source, summarizer::frame_summary(&summary));
        // The replacement must genuinely lower the next request's pressure.
        if estimate_message(&checkpoint) >= range.shadowed_tokens {
            let _ = self.session.append(
                "compaction/end",
                json!({
                    "compactionId": compaction_id,
                    "error": "summary is not smaller than the shadowed content",
                }),
                AppendOptions::default(),
            );
            return Err(LlmError::code(
                "COMPACTION_NOT_SMALLER",
                format!(
                    "summary is not smaller than the shadowed content ({} >= {} estimated tokens)",
                    estimate_message(&checkpoint),
                    range.shadowed_tokens
                ),
            ));
        }

        let summary_seq = self
            .session
            .append(
                "compaction/summary",
                json!({
                    "compactionId": compaction_id,
                    "summary": summary.clone(),
                    "shadowedRange": { "start": range.start, "end": range.end },
                    "shadowedSeqs": range.shadowed.clone(),
                    "shadowedTokenCount": range.shadowed_tokens,
                    "provider": self.route.id,
                    "model": self.profile.id,
                    "maxTokens": spec.headroom_tokens,
                }),
                AppendOptions::default(),
            )
            .map_err(compaction_io)?;

        let mut cites = Vec::with_capacity(range.shadowed.len() + 2);
        cites.push(start_seq);
        cites.push(summary_seq);
        cites.extend(range.shadowed.iter().copied());
        let value = serde_json::to_value(&checkpoint)
            .map_err(|error| LlmError::code("COMPACTION_SERIALIZE", error.to_string()))?;
        self.session
            .append(
                "user/message",
                value,
                AppendOptions {
                    surface: Some(SurfaceOp::Replace {
                        start_seq: range.start,
                        end_seq: range.end,
                    }),
                    source_event_seqs: Some(cites),
                    ..Default::default()
                },
            )
            .map_err(compaction_io)?;
        self.session
            .append(
                "compaction/end",
                json!({ "compactionId": compaction_id }),
                AppendOptions::default(),
            )
            .map_err(compaction_io)?;

        Ok(CompactionOutcome {
            shadowed: range.shadowed.len(),
            summary,
        })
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
