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
    Context {
        #[serde(skip_serializing_if = "Option::is_none")]
        input_tokens: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        output_tokens: Option<u64>,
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
