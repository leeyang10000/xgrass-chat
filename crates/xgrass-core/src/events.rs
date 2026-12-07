//! The single wire shape both shells emit. Tauri forwards each value as a
//! `chat-event` payload; Axum forwards the same JSON over SSE.

use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    ToolEnd {
        tool_call_id: String,
        tool_name: String,
        content: String,
        is_error: bool,
        details: Option<Value>,
    },
    /// Optional context/usage note; accepted by the UI but not required.
    ///
    /// `first_token_ms` measures this LLM call's TurnStart up to its first
    /// non-empty thinking/text delta; `decode_ms` measures that first token
    /// to this call's Done. Both are absent when the call produced no text.
    Context {
        #[serde(skip_serializing_if = "Option::is_none")]
        input_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        output_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        first_token_ms: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        decode_ms: Option<u64>,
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
    },
    TurnStart {
        turn: u64,
    },
    TurnEnd {
        turn: u64,
        duration_ms: u64,
    },
    ScheduleCreated {
        schedule: Value,
    },
    ScheduleTrigger {
        schedule: Value,
        occurrence_at: i64,
    },
    Done {
        #[serde(skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
    },
    Error {
        message: String,
    },
}

impl ChatEvent {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| {
            "{\"type\":\"error\",\"message\":\"event serialization failed\"}".to_string()
        })
    }
}
