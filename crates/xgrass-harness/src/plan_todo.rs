//! Cursor-style Plan mode and todo protocol.
//!
//! Plan mode is a composer mode chosen from the mode menu or the `/plan`
//! command; the model cannot switch modes itself. While active only a
//! read-only whitelist may run; `exit_plan_mode` submits a markdown plan and
//! the user either approves, asks for revisions, or closes the card (returning
//! the turn to the user). Todos use Cursor's `id` / `merge` / `cancelled`
//! protocol instead of DSH's whole-table `{content,status}` replacement.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use async_trait::async_trait;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::llm::{codes, ContentBlock, Message, MessageSource, ToolSchema};
use crate::tool::{Tool, ToolCallRequest, ToolContext, ToolGate, ToolOutcome};

/// Composer mode chosen by the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposerMode {
    Agent,
    Plan,
}

impl ComposerMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Plan => "plan",
        }
    }
}

/// Projected plan state sent to the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanProjection {
    pub active: bool,
    pub pending: bool,
}

/// Plan-mode state machine. Mode changes apply at a step boundary.
pub struct PlanMode {
    active: AtomicBool,
    wanted: Mutex<ComposerMode>,
    on_change: Mutex<Option<Arc<dyn Fn(bool) + Send + Sync>>>,
}

impl PlanMode {
    /// Start in Agent or Plan mode.
    pub fn new(active: bool) -> Self {
        Self {
            active: AtomicBool::new(active),
            wanted: Mutex::new(if active {
                ComposerMode::Plan
            } else {
                ComposerMode::Agent
            }),
            on_change: Mutex::new(None),
        }
    }

    /// Attach a log-only `plan/mode` writer.
    pub fn set_on_change(&self, callback: Arc<dyn Fn(bool) + Send + Sync>) {
        *self.on_change.lock().expect("plan on_change lock") = Some(callback);
    }

    /// Whether Plan mode is currently active.
    pub fn active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    /// Current projection (`pending` is `wanted !== active`).
    pub fn projection(&self) -> PlanProjection {
        let active = self.active();
        let wanted = *self.wanted.lock().expect("plan wanted lock");
        PlanProjection {
            active,
            pending: (wanted == ComposerMode::Plan) != active,
        }
    }

    /// Ask for a mode; the change is applied at the next step boundary.
    pub fn request(&self, mode: ComposerMode) {
        *self.wanted.lock().expect("plan wanted lock") = mode;
    }

    /// Apply a queued mode change at a step boundary. Returns the new mode when
    /// it changed.
    pub fn apply_at_step_boundary(&self) -> Option<bool> {
        let wanted = *self.wanted.lock().expect("plan wanted lock");
        let wanted_active = wanted == ComposerMode::Plan;
        if wanted_active == self.active() {
            return None;
        }
        self.active.store(wanted_active, Ordering::SeqCst);
        if let Some(callback) = self
            .on_change
            .lock()
            .expect("plan on_change lock")
            .as_ref()
        {
            callback(wanted_active);
        }
        Some(wanted_active)
    }

    /// Switch immediately (used by an approved `exit_plan_mode`).
    pub fn set_active(&self, active: bool) {
        *self.wanted.lock().expect("plan wanted lock") = if active {
            ComposerMode::Plan
        } else {
            ComposerMode::Agent
        };
        if self.active.swap(active, Ordering::SeqCst) != active {
            if let Some(callback) = self
                .on_change
                .lock()
                .expect("plan on_change lock")
                .as_ref()
            {
                callback(active);
            }
        }
    }
}

/// Tools Plan mode allows outright.
pub const PLAN_READ_ONLY_TOOLS: &[&str] = &[
    "read",
    "read_image",
    "glob",
    "grep",
    "web_search",
    "web_fetch",
    "ask_user_question",
    "todo_write",
    "exit_plan_mode",
    "skill",
    "list_agents",
    "job_list",
    "job_output",
    "terminal_list",
    "terminal_read",
    "user_terminal_list",
    "user_terminal_read",
    "schedule_list",
    "schedule_view",
    "list_mcp_resources",
    "list_mcp_resource_templates",
    "read_mcp_resource",
];

enum McpReadOnly {
    Set(Arc<RwLock<BTreeSet<String>>>),
    Dynamic(Arc<dyn Fn() -> BTreeSet<String> + Send + Sync>),
}

/// Gate enforcing the Plan read-only whitelist.
pub struct PlanModeGate {
    plan: Arc<PlanMode>,
    mcp_read_only: McpReadOnly,
}

impl PlanModeGate {
    pub fn new(plan: Arc<PlanMode>, mcp_read_only: Arc<RwLock<BTreeSet<String>>>) -> Self {
        Self {
            plan,
            mcp_read_only: McpReadOnly::Set(mcp_read_only),
        }
    }

    /// Build a gate whose read-only MCP set is re-read on every call, so tools
    /// loaded later in the session are classified without a pipeline rebuild.
    pub fn dynamic(
        plan: Arc<PlanMode>,
        provider: Arc<dyn Fn() -> BTreeSet<String> + Send + Sync>,
    ) -> Self {
        Self {
            plan,
            mcp_read_only: McpReadOnly::Dynamic(provider),
        }
    }

    fn read_only(&self) -> BTreeSet<String> {
        match &self.mcp_read_only {
            McpReadOnly::Set(set) => set.read().expect("mcp read-only lock").clone(),
            McpReadOnly::Dynamic(provider) => provider(),
        }
    }
}

#[async_trait]
impl ToolGate for PlanModeGate {
    async fn before(
        &self,
        _ctx: &ToolContext,
        call: &ToolCallRequest,
        _arguments: &mut Value,
    ) -> Result<(), ToolOutcome> {
        if !self.plan.active() {
            return Ok(());
        }
        if PLAN_READ_ONLY_TOOLS.contains(&call.name.as_str()) {
            return Ok(());
        }
        if call.name.starts_with("mcp__") {
            if call.name.ends_with("__load_tools") || self.read_only().contains(&call.name) {
                return Ok(());
            }
        }
        Err(ToolOutcome::failure(
            &call.name,
            codes::PLAN_MODE_DENIED,
            format!(
                "{} is not available in Plan mode; submit a plan with exit_plan_mode first",
                call.name
            ),
        ))
    }
}

/// User decision on a submitted plan.
#[derive(Clone, Debug, PartialEq)]
pub enum PlanReviewOutcome {
    Approved,
    Revise { feedback: String },
    Closed,
}

/// UI seam for the plan review card.
#[async_trait]
pub trait PlanReviewer: Send + Sync {
    async fn review(&self, plan: &str, title: &str) -> PlanReviewOutcome;
}

/// Parse the first markdown heading; the card title uses it.
pub fn first_heading(plan: &str) -> Option<String> {
    let regex = Regex::new(r"^#{1,6}\s+(.+?)\s*$").expect("valid heading regex");
    plan.lines()
        .find_map(|line| regex.captures(line).map(|captures| captures[1].to_string()))
}

/// The plan policy section appended to the system prompt while active.
pub fn plan_policy_section() -> &'static str {
    "## Plan mode\nPlan mode is active. Follow the plan-mode instructions. Use only read-only tools to investigate; do not write files or run shell commands. When you have a concrete plan, call exit_plan_mode with a markdown plan that starts with a heading. The user must approve it before you leave Plan mode."
}

/// Narration injected when the mode changes.
pub fn plan_narration(active: bool) -> Message {
    Message::injected(
        MessageSource::kind("plan-mode"),
        vec![ContentBlock::text(if active {
            "Plan mode is active. Investigate read-only and submit a plan with exit_plan_mode."
        } else {
            "Plan mode is off. You may execute the approved plan now."
        })],
    )
}

/// `exit_plan_mode` tool.
pub struct ExitPlanModeTool {
    plan: Arc<PlanMode>,
    reviewer: Arc<dyn PlanReviewer>,
}

impl ExitPlanModeTool {
    pub fn new(plan: Arc<PlanMode>, reviewer: Arc<dyn PlanReviewer>) -> Self {
        Self { plan, reviewer }
    }
}

#[async_trait]
impl Tool for ExitPlanModeTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "exit_plan_mode",
            "Submit a markdown plan for user approval. Must start with a heading. On approval Plan mode ends; on revision the error carries the user's feedback; closing the card returns the turn to the user.",
            json!({
                "type": "object",
                "properties": {
                    "plan": { "type": "string", "description": "The plan in markdown, starting with a # heading." }
                },
                "required": ["plan"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(plan) = args.get("plan").and_then(Value::as_str) else {
            return ToolOutcome::failure(
                "exit_plan_mode",
                "INVALID_ARGUMENTS",
                "missing plan",
            );
        };
        let Some(title) = first_heading(plan) else {
            return ToolOutcome::failure(
                "exit_plan_mode",
                "INVALID_ARGUMENTS",
                "plan must start with a markdown heading",
            );
        };
        match self.reviewer.review(plan, &title).await {
            PlanReviewOutcome::Approved => {
                self.plan.set_active(false);
                ToolOutcome::success(json!({ "approved": true }).to_string())
            }
            PlanReviewOutcome::Revise { feedback } => {
                let mut outcome = ToolOutcome::failure(
                    "exit_plan_mode",
                    "PLAN_REVISION_REQUESTED",
                    format!("The user asked for revisions:\n{feedback}"),
                );
                outcome.meta = Some(json!({ "title": title, "plan": plan }));
                outcome
            }
            PlanReviewOutcome::Closed => {
                let mut outcome =
                    ToolOutcome::success(json!({ "approved": false }).to_string());
                outcome.conclude_turn = true;
                outcome
            }
        }
    }
}

/// Todo status.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    Pending,
    InProgress,
    Completed,
    Cancelled,
}

impl TodoStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
        }
    }
}

/// One todo item in the Cursor protocol.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TodoItem {
    pub id: String,
    pub content: String,
    pub status: TodoStatus,
}

/// Persistence behind `todo_write`.
#[async_trait]
pub trait TodoBackend: Send + Sync {
    async fn write(&self, items: Vec<TodoItem>, merge: bool) -> Result<Vec<TodoItem>, String>;
}

/// Apply one `todo_write` call onto a current list, enforcing Cursor's id and
/// status rules. Shared by the in-memory store and SQLite persistence.
pub fn apply_todo_write(
    current: &mut Vec<TodoItem>,
    items: Vec<TodoItem>,
    merge: bool,
) -> Result<Vec<TodoItem>, String> {
    if merge {
        for item in items {
            if let Some(existing) = current.iter_mut().find(|value| value.id == item.id) {
                *existing = item;
            } else {
                current.push(item);
            }
        }
    } else {
        *current = items;
    }
    let mut seen = BTreeSet::new();
    if let Some(duplicate) = current.iter().find(|item| !seen.insert(item.id.clone())) {
        return Err(format!("duplicate todo id {:?}", duplicate.id));
    }
    if current
        .iter()
        .filter(|item| item.status == TodoStatus::InProgress)
        .count()
        > 1
    {
        return Err("at most one todo may be in_progress".into());
    }
    Ok(current.clone())
}

/// In-memory todo store used by tests and by the shell before SQLite wiring.
#[derive(Default)]
pub struct MemoryTodoStore {
    items: Mutex<Vec<TodoItem>>,
}

impl MemoryTodoStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl TodoBackend for MemoryTodoStore {
    async fn write(&self, items: Vec<TodoItem>, merge: bool) -> Result<Vec<TodoItem>, String> {
        let mut current = self.items.lock().expect("todo lock");
        apply_todo_write(&mut current, items, merge)
    }
}

/// `todo_write` tool.
pub struct TodoWriteTool {
    backend: Arc<dyn TodoBackend>,
}

impl TodoWriteTool {
    pub fn new(backend: Arc<dyn TodoBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Tool for TodoWriteTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "todo_write",
            "Update the task checklist. New lists need at least two items. Use merge to update existing ids and cancelled to drop an item from the checklist.",
            json!({
                "type": "object",
                "properties": {
                    "merge": { "type": "boolean", "description": "Merge by id instead of replacing the whole list. Defaults to false." },
                    "todos": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": { "type": "string", "description": "Stable todo id." },
                                "content": { "type": "string", "description": "Task text." },
                                "status": { "type": "string", "enum": ["pending", "in_progress", "completed", "cancelled"] }
                            },
                            "required": ["id", "content", "status"]
                        }
                    }
                },
                "required": ["todos"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(raw) = args.get("todos").and_then(Value::as_array) else {
            return ToolOutcome::failure(
                "todo_write",
                "INVALID_ARGUMENTS",
                "todos must be an array",
            );
        };
        let merge = args.get("merge").and_then(Value::as_bool).unwrap_or(false);
        if !merge && raw.len() < 2 {
            return ToolOutcome::failure(
                "todo_write",
                "INVALID_ARGUMENTS",
                "a new todo list needs at least two items",
            );
        }
        let mut items = Vec::new();
        let mut in_progress = 0;
        for value in raw {
            let Some(id) = value.get("id").and_then(Value::as_str) else {
                return ToolOutcome::failure("todo_write", "INVALID_ARGUMENTS", "missing todo id");
            };
            let Some(content) = value.get("content").and_then(Value::as_str) else {
                return ToolOutcome::failure(
                    "todo_write",
                    "INVALID_ARGUMENTS",
                    format!("todo {id} is missing content"),
                );
            };
            let status = match value.get("status").and_then(Value::as_str) {
                Some("pending") => TodoStatus::Pending,
                Some("in_progress") => {
                    in_progress += 1;
                    TodoStatus::InProgress
                }
                Some("completed") => TodoStatus::Completed,
                Some("cancelled") => TodoStatus::Cancelled,
                other => {
                    return ToolOutcome::failure(
                        "todo_write",
                        "INVALID_ARGUMENTS",
                        format!("todo {id} has invalid status {other:?}"),
                    )
                }
            };
            items.push(TodoItem {
                id: id.to_string(),
                content: content.to_string(),
                status,
            });
        }
        if in_progress > 1 {
            return ToolOutcome::failure(
                "todo_write",
                "INVALID_ARGUMENTS",
                "at most one todo may be in_progress",
            );
        }
        match self.backend.write(items, merge).await {
            Ok(items) => {
                let checklist = items
                    .iter()
                    .filter(|item| item.status != TodoStatus::Cancelled)
                    .map(|item| {
                        let mark = match item.status {
                            TodoStatus::Completed => "x",
                            TodoStatus::InProgress => "~",
                            _ => " ",
                        };
                        format!("- [{mark}] {}", item.content)
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                let data = serde_json::to_value(&items).unwrap_or(Value::Array(Vec::new()));
                ToolOutcome::success(format!("Update todo list\n{checklist}"))
                    .with_meta(json!({ "todos": data.clone() }))
                    .with_log_event("todo/write", json!({ "todos": data }))
            }
            Err(message) => ToolOutcome::failure("todo_write", "TODO_FAILED", message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[tokio::test]
    async fn dynamic_read_only_set_classifies_late_mcp_tools() {
        let plan = Arc::new(PlanMode::new(true));
        let armed = Arc::new(AtomicBool::new(false));
        let flag = armed.clone();
        let gate = PlanModeGate::dynamic(
            plan,
            Arc::new(move || {
                if flag.load(Ordering::SeqCst) {
                    BTreeSet::from(["mcp__srv__read".to_string()])
                } else {
                    BTreeSet::new()
                }
            }),
        );
        let call = ToolCallRequest {
            id: "c".into(),
            name: "mcp__srv__read".into(),
            arguments: "{}".into(),
        };
        assert_eq!(
            gate.before(&context(), &call, &mut json!({}))
                .await
                .unwrap_err()
                .error
                .unwrap()
                .code,
            codes::PLAN_MODE_DENIED
        );
        armed.store(true, Ordering::SeqCst);
        gate.before(&context(), &call, &mut json!({})).await.unwrap();
    }

    struct Approve;
    #[async_trait]
    impl PlanReviewer for Approve {
        async fn review(&self, _plan: &str, _title: &str) -> PlanReviewOutcome {
            PlanReviewOutcome::Approved
        }
    }

    struct Revise;
    #[async_trait]
    impl PlanReviewer for Revise {
        async fn review(&self, _plan: &str, _title: &str) -> PlanReviewOutcome {
            PlanReviewOutcome::Revise {
                feedback: "add tests".into(),
            }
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
            plan_mode: true,
        }
    }

    #[test]
    fn mode_changes_apply_at_step_boundaries_and_expose_pending() {
        let plan = PlanMode::new(false);
        plan.request(ComposerMode::Plan);
        assert_eq!(
            plan.projection(),
            PlanProjection {
                active: false,
                pending: true
            }
        );
        assert_eq!(plan.apply_at_step_boundary(), Some(true));
        assert!(plan.active());
        assert!(!plan.projection().pending);
    }

    #[tokio::test]
    async fn plan_gate_allows_read_only_and_rejects_mutation() {
        let plan = Arc::new(PlanMode::new(true));
        let gate = PlanModeGate::new(plan, Arc::new(RwLock::new(BTreeSet::new())));
        gate.before(
            &context(),
            &ToolCallRequest {
                id: "c".into(),
                name: "read".into(),
                arguments: "{}".into(),
            },
            &mut json!({}),
        )
        .await
        .unwrap();
        let outcome = gate
            .before(
                &context(),
                &ToolCallRequest {
                    id: "c".into(),
                    name: "bash".into(),
                    arguments: "{}".into(),
                },
                &mut json!({}),
            )
            .await
            .unwrap_err();
        assert_eq!(outcome.error.unwrap().code, codes::PLAN_MODE_DENIED);
    }

    #[test]
    fn headings_title_the_plan_card() {
        assert_eq!(first_heading("# Fix the bug\nbody"), Some("Fix the bug".into()));
        assert_eq!(first_heading("no heading"), None);
    }

    #[tokio::test]
    async fn approval_leaves_plan_mode_and_revision_returns_feedback() {
        let plan = Arc::new(PlanMode::new(true));
        let tool = ExitPlanModeTool::new(plan.clone(), Arc::new(Approve));
        let outcome = tool
            .execute(&context(), json!({ "plan": "# Plan\nDo it" }))
            .await;
        assert!(outcome.error.is_none());
        assert!(!plan.active());

        let plan = Arc::new(PlanMode::new(true));
        let tool = ExitPlanModeTool::new(plan, Arc::new(Revise));
        let outcome = tool
            .execute(&context(), json!({ "plan": "# Plan\nDo it" }))
            .await;
        assert_eq!(outcome.error.unwrap().code, "PLAN_REVISION_REQUESTED");
    }

    #[tokio::test]
    async fn todos_validate_and_merge() {
        let store = Arc::new(MemoryTodoStore::new());
        let tool = TodoWriteTool::new(store);
        let outcome = tool
            .execute(
                &context(),
                json!({ "todos": [{ "id": "a", "content": "one", "status": "pending" }] }),
            )
            .await;
        assert_eq!(outcome.error.unwrap().code, "INVALID_ARGUMENTS");
        let outcome = tool
            .execute(
                &context(),
                json!({
                    "todos": [
                        { "id": "a", "content": "one", "status": "pending" },
                        { "id": "b", "content": "two", "status": "in_progress" }
                    ]
                }),
            )
            .await;
        assert!(outcome.content[0].as_text().unwrap().contains("- [~] two"));
        let meta = outcome.meta.expect("todo meta");
        assert_eq!(meta["todos"].as_array().unwrap().len(), 2);
        let outcome = tool
            .execute(
                &context(),
                json!({
                    "merge": true,
                    "todos": [{ "id": "b", "content": "two", "status": "completed" }]
                }),
            )
            .await;
        assert!(outcome.content[0].as_text().unwrap().contains("- [x] two"));
    }
}
