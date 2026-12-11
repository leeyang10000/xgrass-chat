//! One-shot conversation summarization and checkpoint framing.
//!
//! The auxiliary request replays the conversation's own system prompt, tools,
//! and shadowed messages, then appends the compaction instruction as the final
//! user message. That keeps the call a prefix of the last routed request, so
//! provider prefix caches stay warm.

use futures::StreamExt;
use tokio_util::sync::CancellationToken;

use crate::llm::{
    codes, ContentBlock, FinishReason, GenerateOptions, LlmError, LlmRuntime, Message,
    ModelProfile, ProviderRoute, StreamChunk, ToolHistory, ToolSchema,
};

/// Tags wrapping the structured summary inside the landed checkpoint.
pub const SUMMARY_OPEN_TAG: &str = "<compacted-summary>";
pub const SUMMARY_CLOSE_TAG: &str = "</compacted-summary>";

/// Framing that makes the replacement user message established context.
pub const CHECKPOINT_PREAMBLE: &str = "This is an automatically generated checkpoint condensing an earlier span of the conversation to free up context. Treat the captured context as established background and build on it without restating it. Continue the task directly from the messages that follow, without acknowledging this checkpoint.";

/// The summarization directive delivered as the final user message, matching
/// DSH `COMPACTION_INSTRUCTION`.
pub const COMPACTION_INSTRUCTION: &str = "You are performing a CONTEXT CHECKPOINT COMPACTION. Create a handoff summary for another LLM that will resume the task.

Include:
- Current progress and key decisions made
- Important context, constraints, or user preferences
- What remains to be done (clear next steps)
- Any critical data, examples, or references needed to continue

Be concise, structured, and focused on helping the next LLM seamlessly continue the work.

- Output only the checkpoint text: do not call any tool.
- If the conversation contains an earlier <compacted-summary> block, preserve facts that are still true and merge newer information into this summary instead of copying it forward.
";

/// Run the summarization call and return its text output. Rejects empty,
/// truncated, failed, and cancelled responses.
#[allow(clippy::too_many_arguments)]
pub async fn summarize(
    runtime: &LlmRuntime,
    route: &ProviderRoute,
    profile: &ModelProfile,
    messages: Vec<Message>,
    tools: &[ToolSchema],
    tool_history: Option<ToolHistory>,
    cancel: CancellationToken,
    session_id: String,
    max_tokens: u64,
) -> Result<String, LlmError> {
    if cancel.is_cancelled() {
        return Err(LlmError::code(codes::ABORTED, "request aborted"));
    }
    let mut options = GenerateOptions::new(route.id.clone(), profile.id.clone());
    options.messages = messages;
    options.tools = tools.to_vec();
    options.tool_history = tool_history;
    options.max_tokens = Some(max_tokens.max(1));
    options.session_id = Some(session_id);
    options.purpose = Some("compaction".into());
    options.cancel = Some(cancel);

    let mut stream = runtime.stream(route, profile, options).await?;
    let mut summary = String::new();
    let mut finish: Option<FinishReason> = None;
    while let Some(item) = stream.next().await {
        let chunk = item?;
        match chunk {
            StreamChunk::TextDelta { text, .. } => summary.push_str(&text),
            StreamChunk::Finish { reason, .. } => finish = Some(reason),
            _ => {}
        }
    }
    match finish {
        Some(FinishReason::Error { failure }) | Some(FinishReason::Aborted { failure }) => {
            return Err(LlmError::new(failure));
        }
        Some(FinishReason::MaxTokens) => {
            return Err(LlmError::code(
                "COMPACTION_MAX_TOKENS",
                "summarization truncated at the token cap (incomplete checkpoint)",
            ));
        }
        _ => {}
    }
    if summary.trim().is_empty() {
        return Err(LlmError::code(
            "COMPACTION_EMPTY_SUMMARY",
            "summarization produced no text summary content",
        ));
    }
    Ok(summary)
}

/// Wrap raw summary text in the durable checkpoint framing.
pub fn frame_summary(summary: &str) -> Vec<ContentBlock> {
    vec![
        ContentBlock::text(format!("{CHECKPOINT_PREAMBLE}\n\n{SUMMARY_OPEN_TAG}")),
        ContentBlock::text(summary.trim()),
        ContentBlock::text(SUMMARY_CLOSE_TAG),
    ]
}

/// Extract the summary body from a framed checkpoint, for the transcript's
/// folded row.
pub fn summary_body(text: &str) -> Option<String> {
    let start = text.find(SUMMARY_OPEN_TAG)? + SUMMARY_OPEN_TAG.len();
    let end = text[start..].find(SUMMARY_CLOSE_TAG)? + start;
    Some(text[start..end].trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_framed_summary_round_trips() {
        let blocks = frame_summary("  did the work  ");
        let text = crate::llm::extract_text_content(&blocks, "\n");
        assert_eq!(summary_body(&text).as_deref(), Some("did the work"));
        assert!(text.contains(CHECKPOINT_PREAMBLE));
    }

    #[test]
    fn a_plain_message_has_no_summary_body() {
        assert!(summary_body("hello").is_none());
    }
}
