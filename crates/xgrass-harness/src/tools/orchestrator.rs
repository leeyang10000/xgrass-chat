//! Lead-only tools: class blueprints, worker instances and task dispatch.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::llm::ToolSchema;
use crate::tool::{Tool, ToolContext, ToolOutcome};

/// Compact card label; longer values are stored truncated.
const TASK_TITLE_MAX_CHARS: usize = 80;

/// One item in a `dispatch_task` call.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DispatchTaskRequest {
    pub sub_agent_id: i64,
    pub task: String,
    /// Short card label in the user's language. Empty falls back to the first
    /// line of `task` in the UI.
    pub title: String,
    /// Worker route chosen from `read_work_models`; both halves travel
    /// together. `None` uses the first enabled worker model, else the chat
    /// model.
    pub provider: Option<String>,
    pub model: Option<String>,
    /// Completed earlier task ids whose deliverables this task revises. The
    /// backend validates ownership/status/paths and injects one bounded
    /// handoff into the fresh child's first turn.
    pub related_task_ids: Vec<i64>,
}

/// Persistence/orchestration seam the shell provides. The lead never touches
/// SQLite or a child runtime directly; every action flows through this trait.
#[async_trait]
pub trait OrchestratorBackend: Send + Sync {
    async fn list_classes(&self) -> Result<Value, String>;
    async fn get_class(&self, id: i64) -> Result<Value, String>;
    async fn create_class(&self, args: Value) -> Result<Value, String>;
    async fn update_class(&self, id: i64, args: Value) -> Result<Value, String>;
    async fn delete_class(&self, id: i64) -> Result<Value, String>;

    async fn list_agents(&self) -> Result<Value, String>;
    async fn get_agent(&self, id: i64) -> Result<Value, String>;
    async fn create_agent(&self, class_id: i64, name: &str) -> Result<Value, String>;
    async fn rename_agent(&self, id: i64, name: &str) -> Result<Value, String>;
    async fn delete_agent(&self, id: i64) -> Result<Value, String>;

    /// Create every task in one call, then start them together. The backend
    /// decides whether to wait for the reports based on the live setting.
    async fn dispatch_tasks(&self, tasks: Vec<DispatchTaskRequest>) -> Result<Value, String>;
    /// `task_id` targets one interrupted task. Omitting it resumes the
    /// instance's latest task when that task is interrupted or waiting;
    /// otherwise new work is dispatched.
    async fn send_subagent(
        &self,
        sub_agent_id: i64,
        task_id: Option<i64>,
        message: &str,
        mode: &str,
        resume_completed: bool,
    ) -> Result<Value, String>;

    /// Interrupt a live instance according to the General `onInterrupt`
    /// setting: ask the worker to wrap up or cancel its loop.
    async fn interrupt_subagent(&self, sub_agent_id: i64) -> Result<Value, String>;
}

fn action<'a>(args: &'a Value, tool: &str) -> Result<&'a str, ToolOutcome> {
    args.get("action")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolOutcome::failure(tool, "INVALID_ARGUMENTS", "missing action"))
}

fn id_arg(args: &Value, tool: &str) -> Result<i64, ToolOutcome> {
    args.get("id")
        .and_then(Value::as_i64)
        .ok_or_else(|| ToolOutcome::failure(tool, "INVALID_ARGUMENTS", "missing numeric id"))
}

fn output(value: Value) -> ToolOutcome {
    ToolOutcome::success(serde_json::to_string_pretty(&value).unwrap_or_default())
}

fn spoken_mentions_task(spoken: &str, id: i64) -> bool {
    spoken.contains(&format!("任务 #{id}")) || spoken.contains(&format!("Task #{id}"))
}

fn looks_cjk(text: &str) -> bool {
    text.chars().any(|ch| {
        ('\u{3400}'..='\u{9FFF}').contains(&ch)
            || ('\u{3040}'..='\u{30FF}').contains(&ch)
            || ('\u{AC00}'..='\u{D7AF}').contains(&ch)
    })
}

fn card_label(card: &Value) -> String {
    let title = card
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let task = card
        .get("task")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let raw = title.or(task).unwrap_or("");
    let mut label: String = raw.chars().take(40).collect();
    if raw.chars().count() > 40 {
        label.push('…');
    }
    label
}

fn join_zh(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [first, second] => format!("{first} 和 {second}"),
        rest => {
            let (last, head) = rest.split_last().unwrap();
            format!("{} 和 {last}", head.join("、"))
        }
    }
}

fn join_en(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [first, second] => format!("{first} and {second}"),
        rest => {
            let (last, head) = rest.split_last().unwrap();
            format!("{}, and {last}", head.join(", "))
        }
    }
}

/// User-facing sentence after a concluding `dispatch_task`, so the lead turn
/// is not silent. Skips ids already written in `spoken`.
pub fn created_task_notice(cards: &[Value], spoken: &str) -> Option<String> {
    let mut ids = Vec::new();
    let mut labels = Vec::new();
    for card in cards {
        let Some(id) = card.get("taskId").and_then(Value::as_i64) else {
            continue;
        };
        if spoken_mentions_task(spoken, id) {
            continue;
        }
        ids.push(id);
        labels.push(card_label(card));
    }
    if ids.is_empty() {
        return None;
    }
    let chinese = labels.iter().any(|label| looks_cjk(label)) || looks_cjk(spoken);
    if chinese {
        let mentions = ids
            .iter()
            .map(|id| format!("任务 #{id}"))
            .collect::<Vec<_>>();
        let joined = join_zh(&mentions);
        if ids.len() == 1 && !labels[0].is_empty() {
            Some(format!("已创建 {joined}，正在处理「{}」。", labels[0]))
        } else {
            Some(format!("已创建 {joined}，正在处理。"))
        }
    } else {
        let mentions = ids
            .iter()
            .map(|id| format!("Task #{id}"))
            .collect::<Vec<_>>();
        let joined = join_en(&mentions);
        if ids.len() == 1 && !labels[0].is_empty() {
            Some(format!("Created {joined} to handle “{}”.", labels[0]))
        } else {
            Some(format!("Created {joined} and it is running."))
        }
    }
}

/// `agent_class` CRUD over class blueprints.
pub struct AgentClassTool {
    backend: Arc<dyn OrchestratorBackend>,
}

impl AgentClassTool {
    pub fn new(backend: Arc<dyn OrchestratorBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Tool for AgentClassTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "agent_class",
            "Manage worker class blueprints. A class snapshots the system prompt, MCP servers, tool allowlist and skills used when a sub-agent starts a task. Creating, updating or deleting a class journals the change.",
            json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["create", "list", "get", "update", "delete"],
                        "description": "create adds a class; list/get read; update changes only provided fields; delete fails while instances exist."
                    },
                    "id": { "type": "number", "description": "Class id for get, update and delete." },
                    "name": { "type": "string", "description": "Class name; required for create." },
                    "description": { "type": "string", "description": "Short human description." },
                    "system_prompt": { "type": "string", "description": "Full worker system prompt for new tasks. Keep reusable classes depth-neutral so each task controls answer length; never hardcode multi-section report, field-table or briefing templates — delivery rules already set the default list shape." },
                    "mcp": { "type": "array", "items": { "type": "string" }, "description": "MCP server names this class may use." },
                    "tools": { "type": "array", "items": { "type": "string" }, "description": "Static tool allowlist registered for the worker. summary, promote and ask_user_question are always available." },
                    "skills": {
                        "type": "array",
                        "description": "Skills copied into the blueprint.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "description": { "type": "string" },
                                "content": { "type": "string" }
                            },
                            "required": ["name"]
                        }
                    }
                },
                "required": ["action"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let result = match action(&args, "agent_class") {
            Ok("list") => self.backend.list_classes().await.map(output),
            Ok("get") => match id_arg(&args, "agent_class") {
                Ok(id) => self.backend.get_class(id).await.map(output),
                Err(outcome) => return outcome,
            },
            Ok("create") => self.backend.create_class(args).await.map(output),
            Ok("update") => match id_arg(&args, "agent_class") {
                Ok(id) => self.backend.update_class(id, args).await.map(output),
                Err(outcome) => return outcome,
            },
            Ok("delete") => match id_arg(&args, "agent_class") {
                Ok(id) => self.backend.delete_class(id).await.map(output),
                Err(outcome) => return outcome,
            },
            Ok(other) => Err(format!("unknown action {other:?}")),
            Err(outcome) => return outcome,
        };
        match result {
            Ok(outcome) => outcome,
            Err(message) => ToolOutcome::failure("agent_class", "CLASS_FAILED", message),
        }
    }
}

/// `sub_agent` instance CRUD.
pub struct SubAgentTool {
    backend: Arc<dyn OrchestratorBackend>,
}

impl SubAgentTool {
    pub fn new(backend: Arc<dyn OrchestratorBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Tool for SubAgentTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "sub_agent",
            "Manage persistent sub-agent instances. An instance keeps its class and task history; dispatch_task gives it work. Names are unique and \"lead\" is reserved.",
            json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["create", "list", "get", "update", "delete"],
                        "description": "create instantiates a class; update renames; delete interrupts a working instance and keeps task history."
                    },
                    "id": { "type": "number", "description": "Instance id for get, update and delete." },
                    "class_id": { "type": "number", "description": "Class id; required for create." },
                    "name": { "type": "string", "description": "Unique instance name; required for create and update." }
                },
                "required": ["action"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let result = match action(&args, "sub_agent") {
            Ok("list") => self.backend.list_agents().await.map(output),
            Ok("get") => match id_arg(&args, "sub_agent") {
                Ok(id) => self.backend.get_agent(id).await.map(output),
                Err(outcome) => return outcome,
            },
            Ok("create") => {
                let Some(class_id) = args.get("class_id").and_then(Value::as_i64) else {
                    return ToolOutcome::failure(
                        "sub_agent",
                        "INVALID_ARGUMENTS",
                        "create requires class_id",
                    );
                };
                let Some(name) = args.get("name").and_then(Value::as_str) else {
                    return ToolOutcome::failure(
                        "sub_agent",
                        "INVALID_ARGUMENTS",
                        "create requires name",
                    );
                };
                self.backend.create_agent(class_id, name).await.map(output)
            }
            Ok("update") => {
                let id = match id_arg(&args, "sub_agent") {
                    Ok(id) => id,
                    Err(outcome) => return outcome,
                };
                let Some(name) = args.get("name").and_then(Value::as_str) else {
                    return ToolOutcome::failure(
                        "sub_agent",
                        "INVALID_ARGUMENTS",
                        "update requires name",
                    );
                };
                self.backend.rename_agent(id, name).await.map(output)
            }
            Ok("delete") => match id_arg(&args, "sub_agent") {
                Ok(id) => self.backend.delete_agent(id).await.map(output),
                Err(outcome) => return outcome,
            },
            Ok(other) => Err(format!("unknown action {other:?}")),
            Err(outcome) => return outcome,
        };
        match result {
            Ok(outcome) => outcome,
            Err(message) => ToolOutcome::failure("sub_agent", "SUBAGENT_FAILED", message),
        }
    }
}

/// `dispatch_task`: enqueue one task or a batch of parallel tasks.
pub struct DispatchTaskTool {
    backend: Arc<dyn OrchestratorBackend>,
}

impl DispatchTaskTool {
    pub fn new(backend: Arc<dyn OrchestratorBackend>) -> Self {
        Self { backend }
    }

    /// Accept the single-task shorthand or a `tasks` array. Every entry names
    /// an instance and the user's goal for that instance. `provider` and
    /// `model` optionally pin the worker route from `read_work_models`.
    fn requests(args: &Value) -> Result<Vec<DispatchTaskRequest>, String> {
        if let Some(items) = args.get("tasks").and_then(Value::as_array) {
            if items.is_empty() {
                return Err("tasks must not be empty".into());
            }
            return items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    let sub_agent_id = item
                        .get("sub_agent_id")
                        .and_then(Value::as_i64)
                        .ok_or_else(|| format!("tasks[{index}] is missing sub_agent_id"))?;
                    let task = item
                        .get("task")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|task| !task.is_empty())
                        .ok_or_else(|| format!("tasks[{index}] is missing task"))?;
                    let (provider, model) =
                        route_args(item).map_err(|message| format!("tasks[{index}]: {message}"))?;
                    let related_task_ids = related_task_ids(item)
                        .map_err(|message| format!("tasks[{index}]: {message}"))?;
                    Ok(DispatchTaskRequest {
                        sub_agent_id,
                        task: task.to_string(),
                        title: task_title(item),
                        provider,
                        model,
                        related_task_ids,
                    })
                })
                .collect();
        }
        let sub_agent_id = args
            .get("sub_agent_id")
            .and_then(Value::as_i64)
            .ok_or_else(|| "missing sub_agent_id".to_string())?;
        let task = args
            .get("task")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|task| !task.is_empty())
            .ok_or_else(|| "missing task".to_string())?;
        let (provider, model) = route_args(args)?;
        let related_task_ids = related_task_ids(args)?;
        Ok(vec![DispatchTaskRequest {
            sub_agent_id,
            task: task.to_string(),
            title: task_title(args),
            provider,
            model,
            related_task_ids,
        }])
    }
}

/// Read the optional `provider` + `model` pair. Half a pair is an error: the
/// backend must never guess which half the lead meant.
fn route_args(args: &Value) -> Result<(Option<String>, Option<String>), String> {
    let provider = args
        .get("provider")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let model = args
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    match (provider, model) {
        (Some(provider), Some(model)) => Ok((Some(provider), Some(model))),
        (None, None) => Ok((None, None)),
        _ => Err("provider and model must be given together".into()),
    }
}

/// Trim and cap the optional card title. Missing or blank becomes empty so
/// older clients and tests still dispatch; the UI then falls back to `task`.
fn task_title(args: &Value) -> String {
    let raw = args
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if raw.is_empty() {
        return String::new();
    }
    raw.chars().take(TASK_TITLE_MAX_CHARS).collect()
}

/// Parse optional positive related task ids, preserving first-seen order and
/// dropping duplicates. Anything other than positive integers is refused.
fn related_task_ids(args: &Value) -> Result<Vec<i64>, String> {
    let Some(value) = args.get("related_task_ids") else {
        return Ok(Vec::new());
    };
    if value.is_null() {
        return Ok(Vec::new());
    }
    let Some(items) = value.as_array() else {
        return Err("related_task_ids must be an array of positive integers".into());
    };
    let mut ids = Vec::new();
    for item in items {
        let id = item
            .as_i64()
            .filter(|id| *id > 0)
            .ok_or_else(|| "related_task_ids must contain only positive integers".to_string())?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

#[async_trait]
impl Tool for DispatchTaskTool {
    fn schema(&self) -> ToolSchema {
        let target = json!({
            "type": "number",
            "description": "Instance id, not class id. Match both the instance's role and its class capabilities to this task. Prefer a capable generalist over an unrelated specialist."
        });
        let task = json!({
            "type": "string",
            "description": "This worker's goal, unseen context, constraints and observable success criteria. When revising a completed task, pass its id in related_task_ids and give only the delta; do not retype the whole old report. Include exact paths (attachments and presented / summary.files paths to reuse). Keep quick checks narrow; identify risks and required verification for consequential work. Cover the request once across tasks; keep coupled changes and integration checks together. No step-by-step instructions, briefing tables or extra reports unless the user asked for that layout."
        });
        let title = json!({
            "type": "string",
            "description": "Required short card title in the user's language: a few words that name the work (for example Fix snake game). Never paste the full goal, a file path, or constraints here; those belong in task."
        });
        let related = json!({
            "type": "array",
            "items": { "type": "number" },
            "description": "Completed earlier task ids whose deliverables this task revises (must be positive, deduped). Creates a NEW task and child session; the backend validates status/paths and injects one bounded handoff (conclusions, delivery batch, exact paths). Use instead of reopening a completed task; omit for unrelated work."
        });
        ToolSchema::new(
            "dispatch_task",
            "Give one or more sub-agents work. Send a single { sub_agent_id, title, task } or a tasks array. Always set title to a short card label; put the full goal in task. In parallel mode entries in one call run together: entries sharing a sub_agent_id are split across cloned instances of that class (name-2, ...), and different instances run side by side up to the global cap. In serial mode tasks stay FIFO, one at a time. Call `read_work_models` first and pick each task's `provider` + `model` from its `workers` list; omitting both uses the first enabled worker model, else the chat model. A provider/model outside that list is refused. A sleeping instance starts immediately; a working instance queues behind its current task. When the user asks to change or extend what a COMPLETED task produced, dispatch a new task with `related_task_ids` (default); it gets a fresh child session and a bounded handoff of the old deliverables edited in place. Never put two tasks that edit the same file in one batch; merge coupled edits into one task. Returns task cards the user can open.",
            json!({
                "type": "object",
                "properties": {
                    "sub_agent_id": target.clone(),
                    "title": title.clone(),
                    "task": task.clone(),
                    "related_task_ids": related.clone(),
                    "provider": { "type": "string", "description": "Worker provider id from `read_work_models.workers`; requires `model`." },
                    "model": { "type": "string", "description": "Worker model id from `read_work_models.workers`; requires `provider`." },
                    "tasks": {
                        "type": "array",
                        "description": "Only for independently useful outcomes. Keep related requests, steps and checks for one outcome in a single task, even if they can run in parallel. In parallel mode tasks sharing a sub_agent_id are split across cloned instances of its class and start together; in serial mode they stay FIFO on the same instance. Use this instead of one dispatch per task or creating an instance per task. Never reference the same deliverable file from two tasks in one batch.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "sub_agent_id": target,
                                "title": title,
                                "task": task,
                                "related_task_ids": related,
                                "provider": { "type": "string", "description": "Worker provider id from `read_work_models.workers`; requires `model`." },
                                "model": { "type": "string", "description": "Worker model id from `read_work_models.workers`; requires `provider`." }
                            },
                            "required": ["sub_agent_id", "title", "task"]
                        }
                    }
                }
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let requests = match Self::requests(&args) {
            Ok(requests) => requests,
            Err(message) => {
                return ToolOutcome::failure("dispatch_task", "INVALID_ARGUMENTS", message)
            }
        };
        match self.backend.dispatch_tasks(requests).await {
            Ok(value) => {
                // Wait mode blocks until the workers settle and returns each
                // report's summary here. When there is a real summary the lead
                // stays in this turn to write the short user-facing answer;
                // failures or empty reports can still end the turn.
                let has_waited_report = value.get("waited").and_then(Value::as_bool) == Some(true)
                    && value
                        .get("reports")
                        .and_then(Value::as_array)
                        .is_some_and(|reports| {
                            reports.iter().any(|report| {
                                report
                                    .get("summary")
                                    .and_then(Value::as_str)
                                    .is_some_and(|summary| !summary.trim().is_empty())
                            })
                        });
                let cards = value
                    .get("taskCards")
                    .and_then(Value::as_array)
                    .cloned()
                    .or_else(|| value.get("taskCard").cloned().map(|card| vec![card]))
                    .unwrap_or_default();
                let mut outcome = output(value);
                if let Some(first) = cards.first().cloned() {
                    // Keep the singular field for older UI builds.
                    outcome = outcome.with_meta(json!({
                        "taskCards": cards,
                        "taskCard": first,
                    }));
                }
                outcome.conclude_turn = !has_waited_report;
                outcome
            }
            Err(message) => ToolOutcome::failure("dispatch_task", "DISPATCH_FAILED", message),
        }
    }
}

/// `send_subagent`: inject a message into a live instance, resume an
/// interrupted task, or start new work.
pub struct SendSubagentTool {
    backend: Arc<dyn OrchestratorBackend>,
}

impl SendSubagentTool {
    pub fn new(backend: Arc<dyn OrchestratorBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Tool for SendSubagentTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "send_subagent",
            "Send a message to a live sub-agent, continue an unfinished task (pending/running/waiting or failed retry) on the same task id/session/directory, or interrupt its current task. An interrupted task was stopped by the user or host: do not resume it from a reminder or status read; only continue it when the user explicitly asks. For a COMPLETED task: do NOT reopen it by default; dispatch a new task with `related_task_ids` so the completed task, report and session stay unchanged. Passing only its task_id without `resume_completed` is refused. Set `resume_completed=true` together with `task_id` only when the user explicitly asks to continue or edit in that original task. The flag without task_id is invalid. With a live loop the message is delivered immediately; without one, an unfinished/failed task is resumed on its existing child session. If that session is missing, locked or the instance is busy with another task, the call explains why and never silently switches to a new task or session. For follow-ups, always pass the original task_id. Omitting it can target an unrelated latest task or start a new session. Never interrupt and dispatch a replacement task just to change it. `action: interrupt` stops the running task the way the General setting says; use only when the user explicitly wants it stopped.",
            json!({
                "type": "object",
                "properties": {
                    "sub_agent_id": { "type": "number", "description": "Target instance id." },
                    "task_id": { "type": "number", "description": "Use the exact matching task id for follow-ups, including additions and corrections. Only reopen a completed task with resume_completed=true and explicit user authorization." },
                    "resume_completed": { "type": "boolean", "description": "Default false. Only true when the user explicitly requires continuing/reopening the named completed task in place; requires task_id. Never set it from a task number alone or a request to revise deliverables (use related dispatch instead)." },
                    "action": {
                        "type": "string",
                        "enum": ["interrupt"],
                        "description": "interrupt the current task; message is ignored. Use only when the user asks to stop, never to revise or retarget a task."
                    },
                    "message": { "type": "string", "description": "Required unless interrupting. For a pending task this replaces the instruction: merge the original goal, still-valid constraints and paths with the change. For a started task send only the change or retry guidance and recheck only affected work. Always target the matching task_id; omitting it after completion starts a fresh worker session without the prior finding or presented / summary.files paths to reuse." }
                },
                "required": ["sub_agent_id"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(sub_agent_id) = args.get("sub_agent_id").and_then(Value::as_i64) else {
            return ToolOutcome::failure(
                "send_subagent",
                "INVALID_ARGUMENTS",
                "missing sub_agent_id",
            );
        };
        if let Some(action) = args.get("action").and_then(Value::as_str) {
            if action != "interrupt" {
                return ToolOutcome::failure(
                    "send_subagent",
                    "INVALID_ARGUMENTS",
                    "action must be interrupt",
                );
            }
            return match self.backend.interrupt_subagent(sub_agent_id).await {
                Ok(value) => output(value),
                Err(message) => ToolOutcome::failure("send_subagent", "SUBAGENT_FAILED", message),
            };
        }
        let Some(message) = args.get("message").and_then(Value::as_str) else {
            return ToolOutcome::failure("send_subagent", "INVALID_ARGUMENTS", "missing message");
        };
        let task_id = args.get("task_id").and_then(Value::as_i64);
        let resume_completed = args
            .get("resume_completed")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if resume_completed && task_id.is_none() {
            return ToolOutcome::failure(
                "send_subagent",
                "INVALID_ARGUMENTS",
                "resume_completed requires task_id",
            );
        }
        // Delivery is always immediate; an older `mode` argument is ignored so
        // a stale prompt cannot turn it back into a queued message.
        match self
            .backend
            .send_subagent(sub_agent_id, task_id, message, "now", resume_completed)
            .await
        {
            Ok(value) => {
                let cards = value
                    .get("taskCards")
                    .and_then(Value::as_array)
                    .cloned()
                    .or_else(|| value.get("taskCard").cloned().map(|card| vec![card]))
                    .unwrap_or_default();
                let mut outcome = output(value);
                if let Some(first) = cards.first().cloned() {
                    outcome = outcome.with_meta(json!({
                        "taskCards": cards,
                        "taskCard": first,
                    }));
                }
                // Delivery or a fresh task hands the turn to the worker; the
                // lead has nothing left to do until it reports back.
                outcome.conclude_turn = true;
                outcome
            }
            Err(message) => ToolOutcome::failure("send_subagent", "SUBAGENT_FAILED", message),
        }
    }
}

/// Register the four lead orchestration tools.
pub fn register_orchestrator_tools(
    pipeline: &mut crate::tool::ToolPipeline,
    backend: Arc<dyn OrchestratorBackend>,
) {
    pipeline.register(Arc::new(AgentClassTool::new(backend.clone())));
    pipeline.register(Arc::new(SubAgentTool::new(backend.clone())));
    pipeline.register(Arc::new(DispatchTaskTool::new(backend.clone())));
    pipeline.register(Arc::new(SendSubagentTool::new(backend)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{StdHostFs, StdHostShell};

    #[derive(Default)]
    struct StubBackend {
        dispatch_response: Option<Value>,
    }

    #[async_trait]
    impl OrchestratorBackend for StubBackend {
        async fn list_classes(&self) -> Result<Value, String> {
            Ok(json!([]))
        }
        async fn get_class(&self, id: i64) -> Result<Value, String> {
            Ok(json!({ "id": id }))
        }
        async fn create_class(&self, _args: Value) -> Result<Value, String> {
            Ok(json!({}))
        }
        async fn update_class(&self, id: i64, _args: Value) -> Result<Value, String> {
            Ok(json!({ "id": id }))
        }
        async fn delete_class(&self, id: i64) -> Result<Value, String> {
            Ok(json!({ "id": id }))
        }
        async fn list_agents(&self) -> Result<Value, String> {
            Ok(json!([]))
        }
        async fn get_agent(&self, id: i64) -> Result<Value, String> {
            Ok(json!({ "id": id }))
        }
        async fn create_agent(&self, class_id: i64, name: &str) -> Result<Value, String> {
            Ok(json!({ "classId": class_id, "name": name }))
        }
        async fn rename_agent(&self, id: i64, name: &str) -> Result<Value, String> {
            Ok(json!({ "id": id, "name": name }))
        }
        async fn delete_agent(&self, id: i64) -> Result<Value, String> {
            Ok(json!({ "id": id }))
        }
        async fn dispatch_tasks(&self, tasks: Vec<DispatchTaskRequest>) -> Result<Value, String> {
            if let Some(response) = &self.dispatch_response {
                return Ok(response.clone());
            }
            let cards: Vec<Value> = tasks
                .iter()
                .enumerate()
                .map(|(index, request)| {
                    json!({
                        "taskId": 7 + index as i64,
                        "relatedTaskIds": request.related_task_ids,
                        "subAgentId": request.sub_agent_id,
                        "subAgentName": "agent-1",
                        "classId": 1,
                        "className": "worker",
                        "task": request.task,
                        "title": request.title,
                        "status": "running",
                    })
                })
                .collect();
            Ok(json!({
                "tasks": cards,
                "taskCards": cards,
                "taskCard": cards.first().cloned(),
            }))
        }
        async fn send_subagent(
            &self,
            sub_agent_id: i64,
            task_id: Option<i64>,
            _message: &str,
            mode: &str,
            _resume_completed: bool,
        ) -> Result<Value, String> {
            Ok(json!({
                "subAgentId": sub_agent_id,
                "delivered": true,
                "resumed": task_id.is_some(),
                "mode": mode,
                "taskId": task_id.unwrap_or(7),
                "taskCard": { "taskId": task_id.unwrap_or(7) },
            }))
        }
        async fn interrupt_subagent(&self, sub_agent_id: i64) -> Result<Value, String> {
            Ok(json!({
                "subAgentId": sub_agent_id,
                "interrupted": true,
                "mode": "stop",
            }))
        }
    }

    fn ctx() -> ToolContext {
        let root = std::env::temp_dir();
        ToolContext {
            call_id: "c1".into(),
            cwd: root.clone(),
            host: Arc::new(StdHostFs::new(&root)),
            shell: Arc::new(StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        }
    }

    #[tokio::test]
    async fn dispatch_forwards_a_worker_route_from_the_lead() {
        let single = DispatchTaskTool::requests(&json!({
            "sub_agent_id": 1,
            "task": "查天气",
            "provider": "p",
            "model": "fast"
        }))
        .unwrap();
        assert_eq!(single[0].provider.as_deref(), Some("p"));
        assert_eq!(single[0].model.as_deref(), Some("fast"));
        assert_eq!(single[0].title, "");

        let batch = DispatchTaskTool::requests(&json!({
            "tasks": [
                { "sub_agent_id": 1, "task": "a", "provider": "p", "model": "fast" },
                { "sub_agent_id": 2, "task": "b" }
            ]
        }))
        .unwrap();
        assert_eq!(batch[1].provider, None);
        assert_eq!(batch[1].model, None);

        // Half a pair is refused instead of letting the backend guess.
        let error = DispatchTaskTool::requests(&json!({
            "sub_agent_id": 1,
            "task": "a",
            "provider": "p"
        }))
        .unwrap_err();
        assert!(error.contains("together"));
    }

    #[test]
    fn dispatch_schema_points_the_lead_at_read_work_models() {
        let schema = DispatchTaskTool::new(Arc::new(StubBackend::default())).schema();
        let description = schema.parameters.to_string();
        assert!(description.contains("provider"));
        assert!(description.contains("model"));
        assert!(schema.description.contains("read_work_models"));
        assert!(schema.description.contains("cloned instances"));
        assert!(schema.description.contains("serial mode tasks stay FIFO"));
        let tasks_description = schema.parameters["properties"]["tasks"]["description"]
            .as_str()
            .unwrap_or_default();
        assert!(tasks_description.contains("cloned instances"));
        assert!(tasks_description.contains("serial mode"));
        let properties = &schema.parameters["properties"];
        let target = &properties["sub_agent_id"];
        assert_eq!(
            target,
            &properties["tasks"]["items"]["properties"]["sub_agent_id"]
        );
        assert!(target["description"]
            .as_str()
            .unwrap_or_default()
            .contains("instance's role and its class capabilities"));
        let single_task = schema.parameters["properties"]["task"]["description"]
            .as_str()
            .unwrap_or_default();
        let batch_task = schema.parameters["properties"]["tasks"]["items"]["properties"]["task"]
            ["description"]
            .as_str()
            .unwrap_or_default();
        assert_eq!(single_task, batch_task);
        assert!(single_task.contains("observable success criteria"));
        assert!(single_task.contains("Cover the request once across tasks"));
        assert!(single_task.contains("integration checks together"));
        let title = schema.parameters["properties"]["title"]["description"]
            .as_str()
            .unwrap_or_default();
        assert!(title.contains("short card title"));
        assert_eq!(
            schema.parameters["properties"]["tasks"]["items"]["required"],
            json!(["sub_agent_id", "title", "task"])
        );
    }

    #[tokio::test]
    async fn dispatch_forwards_a_short_card_title() {
        let single = DispatchTaskTool::requests(&json!({
            "sub_agent_id": 1,
            "title": "  修改贪吃蛇  ",
            "task": "in snake.html 原地修改（同一个文件，不要新建副本）"
        }))
        .unwrap();
        assert_eq!(single[0].title, "修改贪吃蛇");

        let batch = DispatchTaskTool::requests(&json!({
            "tasks": [{
                "sub_agent_id": 1,
                "title": "写周报",
                "task": "根据附件汇总本周进展"
            }]
        }))
        .unwrap();
        assert_eq!(batch[0].title, "写周报");
    }

    #[test]
    fn created_task_notice_writes_a_chinese_sentence() {
        let notice =
            created_task_notice(&[json!({ "taskId": 12, "title": "查深圳实时天气" })], "").unwrap();
        assert!(notice.contains("任务 #12"));
        assert!(notice.contains("查深圳实时天气"));
        assert!(notice.starts_with("已创建"));
    }

    #[test]
    fn created_task_notice_skips_already_mentioned_ids() {
        assert_eq!(
            created_task_notice(
                &[json!({ "taskId": 12, "title": "查深圳实时天气" })],
                "已创建 任务 #12，正在处理。"
            ),
            None
        );
        let notice = created_task_notice(
            &[
                json!({ "taskId": 12, "title": "查深圳" }),
                json!({ "taskId": 13, "title": "查北京" }),
            ],
            "任务 #12",
        )
        .unwrap();
        assert!(!notice.contains("任务 #12"));
        assert!(notice.contains("任务 #13"));
    }

    #[test]
    fn created_task_notice_uses_english_when_the_title_is_latin() {
        let notice =
            created_task_notice(&[json!({ "taskId": 8, "title": "Check the weather" })], "")
                .unwrap();
        assert!(notice.contains("Task #8"));
        assert!(notice.contains("Check the weather"));
        assert!(notice.starts_with("Created"));
    }

    #[tokio::test]
    async fn successful_dispatch_concludes_the_turn() {
        let outcome = DispatchTaskTool::new(Arc::new(StubBackend::default()))
            .execute(&ctx(), json!({ "sub_agent_id": 1, "task": "查天气" }))
            .await;
        assert!(!outcome.is_error);
        assert!(outcome.conclude_turn);
        let meta = outcome.meta.unwrap();
        assert_eq!(meta["taskCard"]["taskId"], 7);
        assert_eq!(meta["taskCards"][0]["taskId"], 7);
    }

    #[tokio::test]
    async fn a_waited_dispatch_with_reports_keeps_the_turn_for_the_short_answer() {
        let backend = StubBackend {
            dispatch_response: Some(json!({
                "tasks": [{ "taskId": 7, "status": "completed" }],
                "taskCards": [{ "taskId": 7, "status": "completed" }],
                "taskCard": { "taskId": 7, "status": "completed" },
                "waited": true,
                "reports": [{
                    "taskId": 7,
                    "status": "completed",
                    "summary": "明天西安晴转多云，0～9℃。"
                }]
            })),
        };
        let outcome = DispatchTaskTool::new(Arc::new(backend))
            .execute(&ctx(), json!({ "sub_agent_id": 1, "task": "查天气" }))
            .await;
        assert!(!outcome.is_error);
        assert!(!outcome.conclude_turn);
    }

    #[tokio::test]
    async fn a_waited_dispatch_without_a_summary_still_concludes_the_turn() {
        for reports in [
            json!([]),
            json!([{ "taskId": 7, "status": "failed", "reason": "error" }]),
            json!([{ "taskId": 7, "status": "completed", "summary": "   " }]),
        ] {
            let backend = StubBackend {
                dispatch_response: Some(json!({
                    "tasks": [{ "taskId": 7, "status": "completed" }],
                    "taskCards": [{ "taskId": 7, "status": "completed" }],
                    "taskCard": { "taskId": 7, "status": "completed" },
                    "waited": true,
                    "reports": reports
                })),
            };
            let outcome = DispatchTaskTool::new(Arc::new(backend))
                .execute(&ctx(), json!({ "sub_agent_id": 1, "task": "查天气" }))
                .await;
            assert!(!outcome.is_error);
            assert!(outcome.conclude_turn);
        }
    }

    #[tokio::test]
    async fn a_batch_dispatch_returns_every_card() {
        let outcome = DispatchTaskTool::new(Arc::new(StubBackend::default()))
            .execute(
                &ctx(),
                json!({
                    "tasks": [
                        { "sub_agent_id": 1, "task": "查天气" },
                        { "sub_agent_id": 2, "task": "写周报" }
                    ]
                }),
            )
            .await;
        assert!(!outcome.is_error);
        assert!(outcome.conclude_turn);
        let meta = outcome.meta.unwrap();
        assert_eq!(meta["taskCards"].as_array().unwrap().len(), 2);
        assert_eq!(meta["taskCards"][1]["subAgentId"], 2);
        assert_eq!(meta["taskCard"]["taskId"], 7);
    }

    #[tokio::test]
    async fn a_batch_item_without_a_task_is_rejected() {
        let outcome = DispatchTaskTool::new(Arc::new(StubBackend::default()))
            .execute(&ctx(), json!({ "tasks": [{ "sub_agent_id": 1 }] }))
            .await;
        assert!(outcome.is_error);
        assert!(!outcome.conclude_turn);
    }

    #[tokio::test]
    async fn successful_send_concludes_the_turn() {
        let outcome = SendSubagentTool::new(Arc::new(StubBackend::default()))
            .execute(&ctx(), json!({ "sub_agent_id": 1, "message": "继续" }))
            .await;
        assert!(!outcome.is_error);
        assert!(outcome.conclude_turn);
    }

    #[tokio::test]
    async fn a_task_id_is_forwarded_for_continue() {
        let outcome = SendSubagentTool::new(Arc::new(StubBackend::default()))
            .execute(
                &ctx(),
                json!({ "sub_agent_id": 1, "task_id": 31, "message": "继续" }),
            )
            .await;
        assert!(!outcome.is_error);
        assert!(outcome.conclude_turn);
        let text = outcome
            .content
            .iter()
            .filter_map(|block| block.as_text())
            .collect::<Vec<_>>()
            .join("\n");
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["taskId"], 31);
        assert_eq!(value["resumed"], true);
        let meta = outcome.meta.unwrap();
        assert_eq!(meta["taskCard"]["taskId"], 31);
        assert_eq!(meta["taskCards"][0]["taskId"], 31);
    }

    #[tokio::test]
    async fn a_legacy_mode_argument_is_ignored_and_delivery_stays_immediate() {
        let outcome = SendSubagentTool::new(Arc::new(StubBackend::default()))
            .execute(
                &ctx(),
                json!({ "sub_agent_id": 1, "message": "继续", "mode": "later" }),
            )
            .await;
        assert!(!outcome.is_error);
        assert!(outcome.conclude_turn);
        let text = outcome
            .content
            .iter()
            .filter_map(|block| block.as_text())
            .collect::<Vec<_>>()
            .join("\n");
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["mode"], "now");
    }

    #[tokio::test]
    async fn an_interrupt_action_needs_no_message() {
        let outcome = SendSubagentTool::new(Arc::new(StubBackend::default()))
            .execute(&ctx(), json!({ "sub_agent_id": 3, "action": "interrupt" }))
            .await;
        assert!(!outcome.is_error);
        assert!(!outcome.conclude_turn);
        let text = outcome
            .content
            .iter()
            .filter_map(|block| block.as_text())
            .collect::<Vec<_>>()
            .join("\n");
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["subAgentId"], 3);
        assert_eq!(value["interrupted"], true);
        assert_eq!(value["mode"], "stop");
    }

    #[test]
    fn schemas_describe_proportional_task_depth() {
        let agent_class = AgentClassTool::new(Arc::new(StubBackend::default()))
            .schema()
            .parameters
            .to_string();
        assert!(agent_class.contains("depth-neutral"));
        assert!(agent_class.contains("never hardcode multi-section report"));
        assert!(!agent_class.contains("unless the class is dedicated"));

        let dispatch = DispatchTaskTool::new(Arc::new(StubBackend::default())).schema();
        let dispatch_args = dispatch.parameters.to_string();
        assert!(dispatch_args.contains("Keep quick checks narrow"));
        assert!(dispatch_args.contains("briefing tables"));
        assert!(dispatch_args.contains("risks and required verification"));
        assert!(!dispatch_args.contains("2-4 sentence"));
        assert!(dispatch_args.contains("task_id"));
        assert!(dispatch_args.contains("presented / summary.files paths to reuse"));
        assert!(!dispatch_args.contains("workspace paths or a markdown file"));

        let send = SendSubagentTool::new(Arc::new(StubBackend::default())).schema();
        let message = send.parameters["properties"]["message"]["description"]
            .as_str()
            .unwrap_or_default();
        assert!(dispatch_args.contains("Keep related requests, steps and checks"));
        assert!(message.contains("pending task this replaces the instruction"));
        assert!(message.contains("Always target the matching task_id"));
        assert!(message.contains("recheck only affected work"));
        assert!(message.contains("starts a fresh worker session"));
        assert!(message.contains("prior finding"));
        assert!(message.contains("task_id"));
        assert!(message.contains("presented / summary.files paths to reuse"));
        assert!(!message.contains("workspace paths or instructions"));
        assert!(send
            .description
            .contains("Never interrupt and dispatch a replacement"));
        assert!(send
            .description
            .contains("do not resume it from a reminder or status read"));
        let action = send.parameters["properties"]["action"]["description"]
            .as_str()
            .unwrap_or_default();
        assert!(action.contains("never to revise"));
    }

    #[tokio::test]
    async fn argument_errors_keep_the_lead_turning() {
        let dispatch = DispatchTaskTool::new(Arc::new(StubBackend::default()))
            .execute(&ctx(), json!({ "sub_agent_id": 1 }))
            .await;
        assert!(dispatch.is_error);
        assert!(!dispatch.conclude_turn);

        let missing_message = SendSubagentTool::new(Arc::new(StubBackend::default()))
            .execute(&ctx(), json!({ "sub_agent_id": 1 }))
            .await;
        assert!(missing_message.is_error);
        assert!(!missing_message.conclude_turn);
    }
}
