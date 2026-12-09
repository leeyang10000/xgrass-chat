//! Subagent tree: delegation, control tools, and settlement notices.
//!
//! The backend owns child sessions and their JSONL logs. This module owns the
//! DSH tool contract, name allocation, depth/concurrency limits, and the
//! model-facing completion and relay messages.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use regex::Regex;
use serde_json::{json, Value};

use crate::llm::{ContentBlock, Message, MessageSource, ToolSchema};
use crate::tool::{Tool, ToolContext, ToolOutcome};

/// Maximum child sessions one owner may run at once.
pub const DEFAULT_MAX_CONCURRENCY: usize = 8;
/// Default delegation depth ceiling.
pub const DEFAULT_MAX_DEPTH: u32 = 1;

/// One child to start.
#[derive(Clone, Debug)]
pub struct SubagentSpec {
    /// 3–5 word description in the user's language.
    pub description: String,
    /// Resolved owner-local name.
    pub name: String,
    /// Task prompt.
    pub prompt: String,
    /// Parent session id.
    pub parent_session: String,
    /// Child session id chosen by the backend.
    pub child_session: String,
    /// `parent.delegationDepth + 1`.
    pub depth: u32,
    /// Fork the parent's completed-turn prefix instead of starting empty.
    pub fork: bool,
}

/// Public status of one child.
#[derive(Clone, Debug, PartialEq)]
pub enum SubagentStatus {
    Running,
    Inactive,
    Corrupt,
    Unsupported,
    Unavailable,
}

impl SubagentStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Inactive => "inactive",
            Self::Corrupt => "corrupt",
            Self::Unsupported => "unsupported",
            Self::Unavailable => "unavailable",
        }
    }
}

/// One agent in `list_agents`.
#[derive(Clone, Debug)]
pub struct SubagentInfo {
    pub name: String,
    pub status: SubagentStatus,
    pub description: Option<String>,
}

/// Child-session backend the shell provides.
#[async_trait]
pub trait SubagentBackend: Send + Sync {
    /// Root session id (`lead`).
    fn root_session(&self) -> String;

    /// Create and start a child. The backend chooses `child_session`.
    async fn spawn(&self, spec: SubagentSpec) -> Result<(), String>;

    /// Every live child visible to the root.
    async fn list(&self) -> Vec<SubagentInfo>;

    /// Deliver a user message to a child; returns the message id.
    async fn send(&self, name: &str, message: &str) -> Result<String, String>;

    /// Wait for the caller's next input (child message or settlement).
    async fn wait(&self, name: &str, timeout: Duration) -> Result<Option<Value>, String>;

    /// Permanently stop a child's external execution.
    async fn interrupt(&self, name: &str) -> Result<(), String>;

    /// Maximum delegation depth.
    fn max_depth(&self) -> u32 {
        DEFAULT_MAX_DEPTH
    }

    /// Maximum concurrent children.
    fn max_concurrency(&self) -> usize {
        DEFAULT_MAX_CONCURRENCY
    }
}

/// Shared subagent control surface.
pub struct SubagentManager {
    backend: Arc<dyn SubagentBackend>,
}

impl SubagentManager {
    pub fn new(backend: Arc<dyn SubagentBackend>) -> Self {
        Self { backend }
    }

    fn name_pattern() -> Regex {
        Regex::new(r"^[a-z][a-z0-9-]{0,31}$").expect("valid subagent name regex")
    }

    async fn resolve_name(&self, requested: Option<&str>) -> Result<String, String> {
        if let Some(name) = requested {
            let name = name.trim();
            if !Self::name_pattern().is_match(name) {
                return Err(format!(
                    "subagent name {name:?} must match ^[a-z][a-z0-9-]{{0,31}}$"
                ));
            }
            if name == "lead" {
                return Err("subagent name \"lead\" is reserved for the root".into());
            }
            return Ok(name.to_string());
        }
        let existing = self.backend.list().await;
        for index in 1..=9999 {
            let candidate = format!("agent-{index}");
            if !existing.iter().any(|info| info.name == candidate) {
                return Ok(candidate);
            }
        }
        Err("could not allocate a subagent name".into())
    }
}

fn schema_subagent(name: &str, description: &str, description_arg: &str) -> ToolSchema {
    ToolSchema::new(
        name,
        description,
        json!({
            "type": "object",
            "properties": {
                "description": { "type": "string", "description": description_arg },
                "name": { "type": "string", "description": "Owner-local name matching ^[a-z][a-z0-9-]{0,31}$; must not be \"lead\". Omit to receive agent-1, agent-2, …" },
                "prompt": { "type": "string", "description": "Full task prompt for the child agent." }
            },
            "required": ["description", "prompt"]
        }),
    )
}

async fn spawn(manager: &SubagentManager, args: &Value, tool: &str, fork: bool) -> ToolOutcome {
    let Some(description) = args.get("description").and_then(Value::as_str) else {
        return ToolOutcome::failure(tool, "INVALID_ARGUMENTS", "missing description");
    };
    let Some(prompt) = args.get("prompt").and_then(Value::as_str) else {
        return ToolOutcome::failure(tool, "INVALID_ARGUMENTS", "missing prompt");
    };
    let requested = args.get("name").and_then(Value::as_str);
    let name = match manager.resolve_name(requested).await {
        Ok(name) => name,
        Err(message) => return ToolOutcome::failure(tool, "INVALID_ARGUMENTS", message),
    };
    let info = manager.backend.list().await;
    let running = info
        .iter()
        .filter(|agent| agent.status == SubagentStatus::Running)
        .count();
    if running >= manager.backend.max_concurrency() {
        return ToolOutcome::failure(
            tool,
            "SUBAGENT_LIMIT",
            format!(
                "at most {} subagents may run at once",
                manager.backend.max_concurrency()
            ),
        );
    }
    let depth = manager.backend.max_depth();
    if depth < 1 {
        return ToolOutcome::failure(
            tool,
            "SUBAGENT_DEPTH",
            "delegation is disabled at this depth",
        );
    }
    let spec = SubagentSpec {
        description: description.to_string(),
        name: name.clone(),
        prompt: prompt.to_string(),
        parent_session: manager.backend.root_session(),
        child_session: String::new(),
        depth: 1,
        fork,
    };
    match manager.backend.spawn(spec).await {
        Ok(()) => ToolOutcome::success(format!("started subagent {name}")).with_meta(json!({
            "subagent": {
                "name": name,
                "status": "running",
                "text": "",
                "tools": [],
            }
        })),
        Err(message) => ToolOutcome::failure(tool, "SUBAGENT_FAILED", message),
    }
}

/// `subagent` tool.
pub struct SubagentTool {
    manager: Arc<SubagentManager>,
}

/// `subagent_fork` tool (same schema, fork semantics).
pub struct SubagentForkTool {
    manager: Arc<SubagentManager>,
}

/// `list_agents` tool.
pub struct ListAgentsTool {
    manager: Arc<SubagentManager>,
}

/// `send_message` tool.
pub struct SendMessageTool {
    manager: Arc<SubagentManager>,
}

/// `wait_agent` tool.
pub struct WaitAgentTool {
    manager: Arc<SubagentManager>,
}

/// `interrupt_agent` tool.
pub struct InterruptAgentTool {
    manager: Arc<SubagentManager>,
}

impl SubagentTool {
    pub fn new(manager: Arc<SubagentManager>) -> Self {
        Self { manager }
    }
}
impl SubagentForkTool {
    pub fn new(manager: Arc<SubagentManager>) -> Self {
        Self { manager }
    }
}
impl ListAgentsTool {
    pub fn new(manager: Arc<SubagentManager>) -> Self {
        Self { manager }
    }
}
impl SendMessageTool {
    pub fn new(manager: Arc<SubagentManager>) -> Self {
        Self { manager }
    }
}
impl WaitAgentTool {
    pub fn new(manager: Arc<SubagentManager>) -> Self {
        Self { manager }
    }
}
impl InterruptAgentTool {
    pub fn new(manager: Arc<SubagentManager>) -> Self {
        Self { manager }
    }
}

#[async_trait]
impl Tool for SubagentTool {
    fn schema(&self) -> ToolSchema {
        schema_subagent(
            "subagent",
            "Start a new subagent with its own session. It runs its own turns and reports back when it settles.",
            "Short 3–5 word description of the delegated task, in the user's current language.",
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        spawn(&self.manager, &args, "subagent", false).await
    }
}

#[async_trait]
impl Tool for SubagentForkTool {
    fn schema(&self) -> ToolSchema {
        schema_subagent(
            "subagent_fork",
            "Start a subagent seeded from this session's completed turns. The fork prefix is fixed at creation.",
            "Short 3–5 word description of the delegated task, in the user's current language.",
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        spawn(&self.manager, &args, "subagent_fork", true).await
    }
}

#[async_trait]
impl Tool for ListAgentsTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "list_agents",
            "List subagents visible to this session.",
            json!({ "type": "object", "properties": {} }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
        let agents = self.manager.backend.list().await;
        let running = agents
            .iter()
            .filter(|agent| agent.status == SubagentStatus::Running)
            .count();
        let list: Vec<Value> = agents
            .iter()
            .map(|agent| {
                json!({
                    "name": agent.name,
                    "status": agent.status.as_str(),
                    "description": agent.description,
                })
            })
            .collect();
        ToolOutcome::success(
            serde_json::to_string_pretty(&json!({
                "running": running,
                "limit": self.manager.backend.max_concurrency(),
                "agents": list,
            }))
            .unwrap_or_default(),
        )
    }
}

#[async_trait]
impl Tool for SendMessageTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "send_message",
            "Send a message to a subagent. It arrives at the child's next step, or starts a new turn when the child is idle.",
            json!({
                "type": "object",
                "properties": {
                    "agent": { "type": "string", "description": "Target agent name." },
                    "message": { "type": "string", "description": "Message text." }
                },
                "required": ["agent", "message"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(agent) = args.get("agent").and_then(Value::as_str) else {
            return ToolOutcome::failure("send_message", "INVALID_ARGUMENTS", "missing agent");
        };
        let Some(message) = args.get("message").and_then(Value::as_str) else {
            return ToolOutcome::failure("send_message", "INVALID_ARGUMENTS", "missing message");
        };
        match self.manager.backend.send(agent, message).await {
            Ok(message_id) => ToolOutcome::success(
                serde_json::to_string_pretty(&json!({ "messageId": message_id }))
                    .unwrap_or_default(),
            ),
            Err(message) => ToolOutcome::failure("send_message", "SUBAGENT_FAILED", message),
        }
    }
}

#[async_trait]
impl Tool for WaitAgentTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "wait_agent",
            "Wait for the next message, settlement notice, or user steer addressed to this session.",
            json!({
                "type": "object",
                "properties": {
                    "timeout_ms": { "type": "number", "description": "Wait in milliseconds from 10000 to 3600000; defaults to 30000." }
                }
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let timeout = args
            .get("timeout_ms")
            .and_then(Value::as_u64)
            .unwrap_or(30_000)
            .clamp(10_000, 3_600_000);
        let root = self.manager.backend.root_session();
        match self
            .manager
            .backend
            .wait(&root, Duration::from_millis(timeout))
            .await
        {
            Ok(Some(value)) => {
                ToolOutcome::success(serde_json::to_string_pretty(&value).unwrap_or_default())
            }
            Ok(None) => ToolOutcome::success("{}"),
            Err(message) => ToolOutcome::failure("wait_agent", "SUBAGENT_FAILED", message),
        }
    }
}

#[async_trait]
impl Tool for InterruptAgentTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "interrupt_agent",
            "Permanently stop a subagent's external execution without waiting. Nested subagents keep running.",
            json!({
                "type": "object",
                "properties": {
                    "agent": { "type": "string", "description": "Target agent name." }
                },
                "required": ["agent"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(agent) = args.get("agent").and_then(Value::as_str) else {
            return ToolOutcome::failure("interrupt_agent", "INVALID_ARGUMENTS", "missing agent");
        };
        match self.manager.backend.interrupt(agent).await {
            Ok(()) => ToolOutcome::success(json!({ "accepted": true }).to_string()),
            Err(message) => ToolOutcome::failure("interrupt_agent", "SUBAGENT_FAILED", message),
        }
    }
}

/// Register the six control tools.
pub fn register_subagent_tools(
    pipeline: &mut crate::tool::ToolPipeline,
    manager: Arc<SubagentManager>,
) {
    pipeline.register(Arc::new(SubagentTool::new(manager.clone())));
    pipeline.register(Arc::new(SubagentForkTool::new(manager.clone())));
    pipeline.register(Arc::new(ListAgentsTool::new(manager.clone())));
    pipeline.register(Arc::new(SendMessageTool::new(manager.clone())));
    pipeline.register(Arc::new(WaitAgentTool::new(manager.clone())));
    pipeline.register(Arc::new(InterruptAgentTool::new(manager)));
}

/// Build the completion notice delivered to the parent.
pub fn subagent_settled_notice(
    name: &str,
    stop_reason: &str,
    closing_message: Option<&str>,
    structured: Option<&Value>,
    diagnostic: Option<&str>,
) -> Message {
    let summary = match stop_reason {
        "completed" => format!("Subagent {name} completed."),
        "aborted" => format!("Subagent {name} was aborted."),
        "max-tokens" => format!("Subagent {name} hit its output limit."),
        "refusal" => format!("Subagent {name} refused the task."),
        "error" => format!("Subagent {name} failed."),
        other => format!("Subagent {name} stopped ({other})."),
    };
    let mut text = summary.clone();
    if let Some(message) = closing_message.filter(|message| !message.trim().is_empty()) {
        text.push_str("\nIts closing message:\n");
        text.push_str(message);
    }
    if let Some(structured) = structured {
        text.push_str("\n\nStructured result: ");
        text.push_str(&serde_json::to_string(structured).unwrap_or_default());
    }
    if let Some(diagnostic) = diagnostic {
        let diagnostic: String = diagnostic.chars().take(4096).collect();
        text.push_str("\n\nDiagnostic:\n");
        text.push_str(&diagnostic);
    }
    Message::injected(
        MessageSource::notice("subagent-settled", summary.clone()),
        vec![ContentBlock::text(text)],
    )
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
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    struct MockBackend {
        agents: Mutex<Vec<SubagentInfo>>,
        spawned: AtomicUsize,
    }

    #[async_trait]
    impl SubagentBackend for MockBackend {
        fn root_session(&self) -> String {
            "root".into()
        }

        async fn spawn(&self, spec: SubagentSpec) -> Result<(), String> {
            self.spawned.fetch_add(1, Ordering::SeqCst);
            self.agents.lock().unwrap().push(SubagentInfo {
                name: spec.name,
                status: SubagentStatus::Running,
                description: Some(spec.description),
            });
            Ok(())
        }

        async fn list(&self) -> Vec<SubagentInfo> {
            self.agents.lock().unwrap().clone()
        }

        async fn send(&self, name: &str, _message: &str) -> Result<String, String> {
            if self
                .agents
                .lock()
                .unwrap()
                .iter()
                .any(|agent| agent.name == name)
            {
                Ok("m1".into())
            } else {
                Err("no such agent".into())
            }
        }

        async fn wait(&self, _name: &str, _timeout: Duration) -> Result<Option<Value>, String> {
            Ok(None)
        }

        async fn interrupt(&self, name: &str) -> Result<(), String> {
            self.agents
                .lock()
                .unwrap()
                .retain(|agent| agent.name != name);
            Ok(())
        }
    }

    fn context() -> ToolContext {
        let root = std::env::temp_dir();
        ToolContext {
            call_id: "c".into(),
            cwd: root.clone(),
            host: Arc::new(crate::host::StdHostFs::new(&root)),
            shell: Arc::new(crate::host::StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        }
    }

    #[tokio::test]
    async fn names_are_allocated_reserved_names_rejected_and_tools_round_trip() {
        let backend = Arc::new(MockBackend {
            agents: Mutex::new(Vec::new()),
            spawned: AtomicUsize::new(0),
        });
        let manager = Arc::new(SubagentManager::new(backend.clone()));
        let tool = SubagentTool::new(manager.clone());
        let outcome = tool
            .execute(
                &context(),
                json!({ "description": "review code", "prompt": "go" }),
            )
            .await;
        assert!(outcome.content[0].as_text().unwrap().contains("agent-1"));
        let meta = outcome.meta.expect("subagent meta");
        assert_eq!(meta["subagent"]["name"], "agent-1");
        let outcome = tool
            .execute(
                &context(),
                json!({ "description": "review code", "name": "lead", "prompt": "go" }),
            )
            .await;
        assert_eq!(outcome.error.unwrap().code, "INVALID_ARGUMENTS");
        let list = ListAgentsTool::new(manager.clone())
            .execute(&context(), json!({}))
            .await;
        assert!(list.content[0].as_text().unwrap().contains("agent-1"));
        let sent = SendMessageTool::new(manager.clone())
            .execute(&context(), json!({ "agent": "agent-1", "message": "hi" }))
            .await;
        assert!(sent.content[0].as_text().unwrap().contains("m1"));
        let interrupted = InterruptAgentTool::new(manager)
            .execute(&context(), json!({ "agent": "agent-1" }))
            .await;
        assert!(interrupted.error.is_none());
        assert_eq!(backend.spawned.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn settlement_notice_uses_the_stop_reason_and_closing_message() {
        let notice = subagent_settled_notice("agent-1", "completed", Some("done"), None, None);
        let text = notice.text("\n");
        assert!(text.contains("Subagent agent-1 completed."));
        assert!(text.contains("Its closing message:"));
        assert!(text.contains("done"));
    }
}
