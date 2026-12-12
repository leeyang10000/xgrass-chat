//! Live sub-agent runtime seam.
//!
//! Persistent instances and task rows live in SQLite; this module only defines
//! the operations a running shell exposes to the lead: dispatch, send,
//! interrupt and inspect. The old six delegation tools are gone.

use async_trait::async_trait;
use serde_json::Value;

use crate::llm::{ContentBlock, Message, MessageSource};

/// Public status of one instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubagentStatus {
    Working,
    Sleeping,
}

impl SubagentStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Sleeping => "sleeping",
        }
    }
}

/// One live child loop.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveAgentInfo {
    pub sub_agent_id: i64,
    pub name: String,
    pub status: SubagentStatus,
    pub task_id: Option<i64>,
}

/// Operations over running child loops.
#[async_trait]
pub trait SubagentBackend: Send + Sync {
    /// Queue a task for an instance and start it when capacity allows.
    async fn spawn_task(&self, sub_agent_id: i64, task: &str) -> Result<Value, String>;

    /// Deliver a message to a live child immediately. A working child reads it
    /// at its next step; a sleeping child at its next turn.
    async fn send(&self, sub_agent_id: i64, message: &str, mode: &str) -> Result<Value, String>;

    /// Interrupt a child loop. Task history is kept. The result reports
    /// `live: true` when a loop was cancelled or nudged, and `live: false`
    /// when the runtime had to settle the task row itself.
    async fn interrupt(&self, sub_agent_id: i64) -> Result<Value, String>;

    /// Live loops only.
    async fn list_live(&self) -> Vec<LiveAgentInfo>;
}

/// Build a peer message delivered to a child.
pub fn agent_message(sender_name: &str, message: &str) -> Message {
    Message::injected(
        MessageSource::notice(
            "agent-message",
            format!("Agent {sender_name} sent a message"),
        ),
        vec![ContentBlock::text(format!(
            "`Agent {sender_name} sent a message: `\n{message}"
        ))],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_are_stable_wire_names() {
        assert_eq!(SubagentStatus::Working.as_str(), "working");
        assert_eq!(SubagentStatus::Sleeping.as_str(), "sleeping");
    }

    #[test]
    fn peer_message_names_the_lead() {
        let message = agent_message("lead", "hello");
        assert!(message.text("\n").contains("Agent lead sent a message"));
        assert!(message.text("\n").contains("hello"));
    }
}
