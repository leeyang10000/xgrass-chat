//! Provider-neutral LLM vocabulary, mirroring DeepSeek Harness
//! `packages/llm/llm/src/types.ts` and `message.ts`.
//!
//! Everything here is wire/log vocabulary: adapters translate provider JSON
//! into [`StreamChunk`]s, the loop assembles them into [`Message`]s, and the
//! JSONL session log stores those messages verbatim.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Stable identity of one durable message.
pub type MessageId = String;
/// Provider-issued tool-call identity.
pub type ToolCallId = String;

/// A durable raster-image reference. Unknown provider fields are preserved.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentRef {
    /// Attachment-service identity.
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Base64-encoded bytes, when the attachment is inline-ready.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    /// Anything the owning attachment service stores beyond the shared shape.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// One named contribution to a `snapshot`-form injected context.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContextSnapshotSection {
    pub name: String,
    pub text: String,
}

/// Exact model-facing content block, tagged by `type`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum ContentBlock {
    /// Plain text visible to the end user.
    Text { text: String },
    /// Reasoning content, distinct from visible text.
    Reasoning { text: String },
    /// A durable image reference.
    Image {
        attachment: AttachmentRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offloaded: Option<bool>,
    },
    /// A durable verbatim file reference.
    File { attachment: AttachmentRef },
    /// A tool invocation requested by the model. `arguments` is the raw JSON
    /// string the model produced, never a parsed value.
    ToolCall {
        id: ToolCallId,
        name: String,
        arguments: String,
    },
    /// Activates one tool declared with `deferLoading` by a historical header.
    ToolAddition { tool_name: String },
    /// Records the dynamic removal of one session-local tool.
    ToolRemoval { tool_name: String },
}

impl ContentBlock {
    /// Construct a text block.
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    /// Construct a reasoning block.
    pub fn reasoning(text: impl Into<String>) -> Self {
        Self::Reasoning { text: text.into() }
    }

    /// Extract text when this is a text block.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text { text } => Some(text),
            _ => None,
        }
    }

    /// Extract raw tool-call arguments when this is a tool call.
    pub fn as_tool_call(&self) -> Option<(&str, &str, &str)> {
        match self {
            Self::ToolCall {
                id,
                name,
                arguments,
            } => Some((id, name, arguments)),
            _ => None,
        }
    }
}

/// Join only text blocks in content order, matching DSH `extractTextContent`.
pub fn extract_text_content(content: &[ContentBlock], separator: &str) -> String {
    content
        .iter()
        .filter_map(ContentBlock::as_text)
        .collect::<Vec<_>>()
        .join(separator)
}

/// Base64 image payload taken from a [`ContentBlock::Image`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineImage {
    pub media_type: String,
    pub data: String,
    pub label: String,
}

/// Images that already carry bytes, in content order.
pub fn inline_images(content: &[ContentBlock]) -> Vec<InlineImage> {
    content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Image { attachment, .. } => {
                let data = attachment.data.clone()?;
                Some(InlineImage {
                    media_type: attachment
                        .media_type
                        .clone()
                        .unwrap_or_else(|| "image/png".into()),
                    data,
                    label: attachment
                        .path
                        .clone()
                        .or_else(|| attachment.media_type.clone())
                        .unwrap_or_else(|| attachment.id.clone()),
                })
            }
            _ => None,
        })
        .collect()
}

/// Text a provider can put on a tool result. Image-only results still get a
/// path caption so the model knows the call succeeded.
pub fn tool_result_text(content: &[ContentBlock]) -> String {
    let text = extract_text_content(content, "\n");
    if !text.is_empty() {
        return text;
    }
    inline_images(content)
        .into_iter()
        .map(|image| format!("[image: {}]", image.label))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Session-log mark for a real human composer/task-popup prompt. Internal:
/// adapters project role and content only, so this never reaches the model.
pub const HUMAN_INPUT_KEY: &str = "xgrassHumanInput";

/// Effort actually sent on one request, plus the one allowed downgrade.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReasoningRequestPolicy {
    /// The user (or worker row) named this level rather than inheriting a default.
    pub explicit: bool,
    /// Picker id (`off|low|high|max|…`).
    pub selected_id: Option<String>,
    /// Protocol spelling sent on the wire; `None` is the protocol's off state.
    pub wire: Option<String>,
    /// One-step lower picker id when a no-progress recovery may drop effort.
    pub lower_id: Option<String>,
    /// Wire spelling for [`Self::lower_id`]; `None` means dropping to off.
    pub lower_wire: Option<String>,
    /// Official DeepSeek Chat Completions: send `thinking.type` when explicit.
    pub supports_explicit_toggle: bool,
}

impl ReasoningRequestPolicy {
    /// Apply the one allowed downgrade in place. Returns whether anything changed.
    pub fn apply_downgrade(&mut self) -> bool {
        let Some(lower_id) = self.lower_id.take() else {
            return false;
        };
        self.selected_id = Some(lower_id);
        self.wire = self.lower_wire.take();
        self.explicit = true;
        true
    }
}

/// Where a message came from. `kind` is an extensible namespace; the optional
/// fields carry what the common producers need (`model` identity, a `tool`
/// call id, or a rich `form`-typed context descriptor).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageSource {
    /// Producer namespace, e.g. `user`, `model`, `tool`, `plan-mode`.
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replay_state: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call_id: Option<ToolCallId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub form: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sections: Option<Vec<ContextSnapshotSection>>,
    /// Any additional producer-declared fields.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl MessageSource {
    /// A direct human prompt source.
    pub fn user() -> Self {
        Self {
            kind: "user".into(),
            ..Default::default()
        }
    }

    /// A composer/task-popup human prompt. Distinct from [`Self::user`] so
    /// scheduled reminders and default `Message::user` tests are not treated
    /// as a first-call.
    pub fn human_input() -> Self {
        let mut source = Self::user();
        source.mark_human_input();
        source
    }

    /// Persist the first-call provenance mark on this source.
    pub fn mark_human_input(&mut self) {
        self.extra
            .insert(HUMAN_INPUT_KEY.to_string(), Value::Bool(true));
    }

    /// Whether this source is a real human composer/task-popup prompt.
    pub fn is_human_input(&self) -> bool {
        self.kind == "user"
            && self
                .extra
                .get(HUMAN_INPUT_KEY)
                .and_then(Value::as_bool)
                .unwrap_or(false)
    }

    /// A source in an arbitrary producer namespace.
    pub fn kind(kind: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            ..Default::default()
        }
    }

    /// A `notice`-form context source with its one-line summary.
    pub fn notice(kind: impl Into<String>, summary: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            form: Some("notice".into()),
            summary: Some(summary.into()),
            ..Default::default()
        }
    }
}

/// One durable conversation message, discriminated by `role`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "lowercase")]
pub enum Message {
    /// Rendered system prompt; empty content sends no prompt.
    System {
        id: MessageId,
        content: Vec<ContentBlock>,
        source: MessageSource,
    },
    /// Incremental session change (tool additions/removals).
    Developer {
        id: MessageId,
        content: Vec<ContentBlock>,
        source: MessageSource,
    },
    /// User-role message, including injected context.
    User {
        id: MessageId,
        content: Vec<ContentBlock>,
        source: MessageSource,
    },
    /// Model-produced assistant message.
    Assistant {
        id: MessageId,
        content: Vec<ContentBlock>,
        source: MessageSource,
    },
    /// One tool result answering a tool call.
    Tool {
        id: MessageId,
        content: Vec<ContentBlock>,
        source: MessageSource,
        tool_call_id: ToolCallId,
        #[serde(default, skip_serializing_if = "is_false")]
        is_error: bool,
    },
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn new_message_id() -> MessageId {
    uuid::Uuid::new_v4().to_string()
}

impl Message {
    /// Role tag of this message.
    pub fn role(&self) -> &'static str {
        match self {
            Self::System { .. } => "system",
            Self::Developer { .. } => "developer",
            Self::User { .. } => "user",
            Self::Assistant { .. } => "assistant",
            Self::Tool { .. } => "tool",
        }
    }

    /// Durable message identity.
    pub fn id(&self) -> &str {
        match self {
            Self::System { id, .. }
            | Self::Developer { id, .. }
            | Self::User { id, .. }
            | Self::Assistant { id, .. }
            | Self::Tool { id, .. } => id,
        }
    }

    /// Model-facing blocks.
    pub fn content(&self) -> &[ContentBlock] {
        match self {
            Self::System { content, .. }
            | Self::Developer { content, .. }
            | Self::User { content, .. }
            | Self::Assistant { content, .. }
            | Self::Tool { content, .. } => content,
        }
    }

    /// Producer source.
    pub fn source(&self) -> &MessageSource {
        match self {
            Self::System { source, .. }
            | Self::Developer { source, .. }
            | Self::User { source, .. }
            | Self::Assistant { source, .. }
            | Self::Tool { source, .. } => source,
        }
    }

    /// Joined text blocks, optionally trimmed and separated.
    pub fn text(&self, separator: &str) -> String {
        extract_text_content(self.content(), separator)
    }

    /// Build a system message from plain text.
    pub fn system(text: impl Into<String>) -> Self {
        let text = text.into();
        Self::System {
            id: new_message_id(),
            content: if text.is_empty() {
                Vec::new()
            } else {
                vec![ContentBlock::text(text)]
            },
            source: MessageSource::kind("system-prompt"),
        }
    }

    /// Build a direct user message from plain text.
    pub fn user(text: impl Into<String>) -> Self {
        Self::User {
            id: new_message_id(),
            content: vec![ContentBlock::text(text)],
            source: MessageSource::user(),
        }
    }

    /// Build a user message carrying injected context with an explicit source.
    pub fn injected(source: MessageSource, blocks: Vec<ContentBlock>) -> Self {
        Self::User {
            id: new_message_id(),
            content: blocks,
            source,
        }
    }

    /// Build an assistant message produced by the given route.
    pub fn assistant(
        content: Vec<ContentBlock>,
        provider: impl Into<String>,
        model: impl Into<String>,
    ) -> Self {
        Self::Assistant {
            id: new_message_id(),
            content,
            source: MessageSource {
                kind: "model".into(),
                provider: Some(provider.into()),
                model: Some(model.into()),
                ..Default::default()
            },
        }
    }

    /// Build a tool result message.
    pub fn tool_result(
        call_id: impl Into<ToolCallId>,
        content: Vec<ContentBlock>,
        is_error: bool,
    ) -> Self {
        let call_id = call_id.into();
        Self::Tool {
            id: new_message_id(),
            content,
            source: MessageSource {
                kind: "tool".into(),
                call_id: Some(call_id.clone()),
                ..Default::default()
            },
            tool_call_id: call_id,
            is_error,
        }
    }

    /// Build a developer message holding tool additions/removals.
    pub fn developer(content: Vec<ContentBlock>, kind: impl Into<String>) -> Self {
        Self::Developer {
            id: new_message_id(),
            content,
            source: MessageSource::kind(kind),
        }
    }
}

/// Token accounting for one model call. Counts are disjoint: `inputTokens`
/// excludes cached input, which is reported by the cache buckets separately.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_read_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_write_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_tokens: Option<u64>,
}

impl TokenUsage {
    /// All-zero accounting.
    pub fn zero() -> Self {
        Self::default()
    }

    /// Billed input tokens: uncached plus cache read/write.
    pub fn billed_input(&self) -> u64 {
        self.input_tokens
            + self.cache_read_tokens.unwrap_or(0)
            + self.cache_write_tokens.unwrap_or(0)
    }

    /// Billed completion tokens. Google reports `thoughtsTokenCount` disjoint
    /// from `candidatesTokenCount`; OpenAI-style `reasoning_tokens` are already
    /// a subset of `output_tokens`. When reasoning exceeds output, add both so
    /// thinking-only max-token retries are not billed as zero.
    pub fn billed_output(&self) -> u64 {
        let reasoning = self.reasoning_tokens.unwrap_or(0);
        if reasoning > self.output_tokens {
            self.output_tokens.saturating_add(reasoning)
        } else {
            self.output_tokens
        }
    }

    /// Add another call's usage into this cumulative total.
    pub fn add_assign(&mut self, other: &TokenUsage) {
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        if let Some(value) = other.total_tokens {
            *self.total_tokens.get_or_insert(0) += value;
        }
        if let Some(value) = other.cache_read_tokens {
            *self.cache_read_tokens.get_or_insert(0) += value;
        }
        if let Some(value) = other.cache_write_tokens {
            *self.cache_write_tokens.get_or_insert(0) += value;
        }
        if let Some(value) = other.reasoning_tokens {
            *self.reasoning_tokens.get_or_insert(0) += value;
        }
    }
}

/// Serializable provider or transport failure facts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LlmFailure {
    pub message: String,
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_retry_after_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

impl LlmFailure {
    /// Build a failure with a message and stable routing code.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: code.into(),
            status: None,
            provider_retry_after_ms: None,
            request_id: None,
        }
    }
}

/// Why a model response stopped. The discriminator is `kind`, not `type`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum FinishReason {
    /// Natural stop.
    Stop,
    /// The model requested one or more tools.
    ToolCalls,
    /// The output-token ceiling was hit.
    MaxTokens,
    /// Caller cancellation interrupted the stream.
    Aborted { failure: LlmFailure },
    /// Provider or transport failure.
    Error { failure: LlmFailure },
}

impl FinishReason {
    /// Whether the turn should end with a failure.
    pub fn failure(&self) -> Option<&LlmFailure> {
        match self {
            Self::Aborted { failure } | Self::Error { failure } => Some(failure),
            _ => None,
        }
    }
}

/// Availaable content-block tag vocabulary for `block-start`.
pub mod block_type {
    pub const TEXT: &str = "text";
    pub const REASONING: &str = "reasoning";
    pub const IMAGE: &str = "image";
    pub const FILE: &str = "file";
    pub const TOOL_CALL: &str = "tool-call";
}

/// Raw streaming protocol emitted by adapters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum StreamChunk {
    /// Opening marker for one content block.
    BlockStart { index: u32, block_type: String },
    /// Incremental visible text.
    TextDelta { index: u32, text: String },
    /// Incremental reasoning text.
    ReasoningDelta { index: u32, text: String },
    /// Incremental tool-call arguments.
    ToolCallDelta {
        index: u32,
        id: ToolCallId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        arguments_delta: String,
    },
    /// Closing marker carrying the assembled block.
    BlockEnd { index: u32, block: ContentBlock },
    /// Adapter-reported usage, emitted before the terminal finish.
    Usage { usage: TokenUsage },
    /// Terminal finish. Nothing may follow it.
    Finish {
        reason: FinishReason,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replay_state: Option<Value>,
    },
}

/// JSON-schema description of a tool, exactly as sent to the model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolSchema {
    /// Requests deferred loading (Anthropic `defer_loading`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defer_loading: Option<bool>,
    pub name: String,
    pub description: String,
    /// JSON Schema object for the arguments.
    pub parameters: Value,
}

impl ToolSchema {
    /// Build a tool schema with a JSON-schema object.
    pub fn new(name: impl Into<String>, description: impl Into<String>, parameters: Value) -> Self {
        Self {
            defer_loading: None,
            name: name.into(),
            description: description.into(),
            parameters,
        }
    }
}

/// Logged tool declarations and update identities since the last reset.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolHistory {
    /// Complete active declarations at the start of this history.
    pub tools: Vec<ToolSchema>,
    /// Ordered developer messages with their resolved additions.
    pub updates: Vec<ToolHistoryUpdate>,
}

/// One developer-message tool addition set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolHistoryUpdate {
    pub message_id: MessageId,
    pub additions: Vec<ToolSchema>,
}

/// Assembles one request's call configuration.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmCallConfig {
    pub provider: String,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub stop: Vec<String>,
}

/// One fully assembled model request.
#[derive(Clone, Debug)]
pub struct GenerateOptions {
    /// Registered provider route selecting the adapter instance.
    pub provider: String,
    /// Provider model id.
    pub model: String,
    /// Adapter-owned reasoning effort.
    pub reasoning_effort: Option<String>,
    /// Effort provenance and the one allowed recovery downgrade.
    pub reasoning_policy: Option<ReasoningRequestPolicy>,
    /// Ordered conversation messages exactly as the provider sees them.
    pub messages: Vec<Message>,
    /// Optional one-shot system prompt.
    pub system: Option<String>,
    /// Tool schemas.
    pub tools: Vec<ToolSchema>,
    /// Session-folded tool history used for route projection.
    pub tool_history: Option<ToolHistory>,
    pub temperature: Option<f64>,
    pub max_tokens: Option<u64>,
    pub stop: Vec<String>,
    /// Cancellation token for the request.
    pub cancel: Option<tokio_util::sync::CancellationToken>,
    /// Session identity stamped for request routing.
    pub session_id: Option<String>,
    /// Provider-neutral auxiliary request purpose.
    pub purpose: Option<String>,
    /// Optional idle timeout for one response stream. `None` leaves the
    /// adapter/env default in charge.
    pub stream_idle_timeout: Option<std::time::Duration>,
}

impl GenerateOptions {
    /// Start a request for one route.
    pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            model: model.into(),
            reasoning_effort: None,
            reasoning_policy: None,
            messages: Vec::new(),
            system: None,
            tools: Vec::new(),
            tool_history: None,
            temperature: None,
            max_tokens: None,
            stop: Vec::new(),
            cancel: None,
            session_id: None,
            purpose: None,
            stream_idle_timeout: None,
        }
    }
}

/// One compact durable record of an attempt's stream. We store raw chunks with
/// their original timestamps; this is the `chunk` arm of DSH's
/// `AssistantStreamRecord` and round-trips losslessly.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum AssistantStreamRecord {
    /// One raw timed stream chunk.
    Chunk { time: i64, chunk: StreamChunk },
}

/// A structured harness error with a stable machine code.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmError {
    pub failure: LlmFailure,
}

impl LlmError {
    /// Build an error from a failure.
    pub fn new(failure: LlmFailure) -> Self {
        Self { failure }
    }

    /// Build an error with a code and message.
    pub fn code(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(LlmFailure::new(code, message))
    }

    /// Stable machine routing code.
    pub fn code_str(&self) -> &str {
        &self.failure.code
    }
}

impl std::fmt::Display for LlmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.failure.code, self.failure.message)
    }
}

impl std::error::Error for LlmError {}

/// Stable provider-neutral failure codes used by this crate.
pub mod codes {
    /// No adapter is registered for the requested `api`.
    pub const NO_ADAPTER: &str = "NO_ADAPTER";
    /// The request was rejected before dispatch.
    pub const INVALID_REQUEST: &str = "INVALID_REQUEST";
    /// The provider returned a non-success HTTP status.
    pub const PROVIDER_HTTP: &str = "PROVIDER_HTTP";
    /// The provider response could not be decoded.
    pub const PROVIDER_PROTOCOL: &str = "PROVIDER_PROTOCOL";
    /// The transport failed.
    pub const TRANSPORT: &str = "TRANSPORT";
    /// The caller aborted the request.
    pub const ABORTED: &str = "ABORTED";
    /// The tool name is unknown.
    pub const UNKNOWN_TOOL: &str = "UNKNOWN_TOOL";
    /// The tool arguments are not valid JSON for the schema.
    pub const INVALID_TOOL_ARGUMENTS: &str = "INVALID_TOOL_ARGUMENTS";
    /// Plan mode rejects this tool.
    pub const PLAN_MODE_DENIED: &str = "PLAN_MODE_DENIED";
    /// The tool was denied by the approval gate.
    pub const TOOL_DENIED: &str = "TOOL_DENIED";
    /// Unknown or unsupported api value.
    pub const UNSUPPORTED_API: &str = "UNSUPPORTED_API";
    /// The provider rejected the request because it exceeded the context
    /// window. Recoverable by compacting the conversation.
    pub const CONTEXT_WINDOW_EXCEEDED: &str = "CONTEXT_WINDOW_EXCEEDED";
    /// Consecutive output-limit steps produced neither text nor tool calls.
    pub const OUTPUT_LIMIT: &str = "OUTPUT_LIMIT";
    /// Thinking-only stream exceeded the local reasoning budget.
    pub const REASONING_BUDGET: &str = "REASONING_BUDGET";
    /// Thinking-only stream started repeating itself.
    pub const REASONING_REPETITION: &str = "REASONING_REPETITION";
    /// The model stopped with neither visible text nor a tool call.
    pub const EMPTY_RESPONSE: &str = "EMPTY_RESPONSE";
}

/// JSON-schema for an empty object (`{}`), the common tool parameter shape.
pub fn empty_object_schema() -> Value {
    serde_json::json!({ "type": "object", "properties": {} })
}

#[cfg(test)]
mod billed_output_tests {
    use super::*;

    #[test]
    fn google_disjoint_thoughts_add_to_output() {
        let usage = TokenUsage {
            output_tokens: 200,
            reasoning_tokens: Some(5000),
            ..TokenUsage::zero()
        };
        assert_eq!(usage.billed_output(), 5200);
    }

    #[test]
    fn openai_reasoning_subset_is_not_double_counted() {
        let usage = TokenUsage {
            output_tokens: 8000,
            reasoning_tokens: Some(7000),
            ..TokenUsage::zero()
        };
        assert_eq!(usage.billed_output(), 8000);
    }

    #[test]
    fn thinking_only_max_tokens_counts_thoughts() {
        let usage = TokenUsage {
            output_tokens: 0,
            reasoning_tokens: Some(8000),
            ..TokenUsage::zero()
        };
        assert_eq!(usage.billed_output(), 8000);
    }
}
