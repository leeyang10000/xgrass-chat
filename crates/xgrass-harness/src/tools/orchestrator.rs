//! Lead-only tools: class blueprints, worker instances and task dispatch.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::llm::ToolSchema;
use crate::tool::{Tool, ToolContext, ToolOutcome};

/// One item in a `dispatch_task` call.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DispatchTaskRequest {
    pub sub_agent_id: i64,
    pub task: String,
    /// Worker route chosen from `read_work_models`; both halves travel
    /// together. `None` uses the first enabled worker model, else the chat
    /// model.
    pub provider: Option<String>,
    pub model: Option<String>,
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
                    "system_prompt": { "type": "string", "description": "Full worker system prompt for new tasks. Keep reusable classes depth-neutral so each task controls answer length; do not hardcode multi-section report or briefing templates unless the class is dedicated to explicit reports." },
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
                    Ok(DispatchTaskRequest {
                        sub_agent_id,
                        task: task.to_string(),
                        provider,
                        model,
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
        Ok(vec![DispatchTaskRequest {
            sub_agent_id,
            task: task.to_string(),
            provider,
            model,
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

#[async_trait]
impl Tool for DispatchTaskTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "dispatch_task",
            "Give one or more sub-agents work. Send a single { sub_agent_id, task } or a tasks array. In parallel mode entries in one call run together: entries sharing a sub_agent_id are split across cloned instances of that class (name-2, ...), and different instances run side by side up to the global cap. In serial mode tasks stay FIFO, one at a time. Call `read_work_models` first and pick each task's `provider` + `model` from its `workers` list; omitting both uses the first enabled worker model, else the chat model. A provider/model outside that list is refused. A sleeping instance starts immediately; a working instance queues behind its current task. Returns task cards the user can open.",
            json!({
                "type": "object",
                "properties": {
                    "sub_agent_id": { "type": "number", "description": "Target instance id for a single task." },
                    "task": { "type": "string", "description": "One precise, brief task in plain language: the goal and its proportional depth; the conditions and constraints the worker cannot see (from chat/memory); the related task_id when this work relates to a prior task; the exact file paths involved (including presented / summary.files paths to reuse). Not curl/python steps or a markdown file for notes. For a casual question ask for a quick check (1-2 sources) and a direct 2-4 sentence answer; reserve structured reports for explicit report requests. Do not add verify-again, cross-check or test-plan requirements unless the user asked. For code work give the repo or path, the symptom or desired behaviour and any constraints, not step-by-step instructions. Put every part of a multi-part request into the task. Never give two parallel tasks the same file to edit." },
                    "provider": { "type": "string", "description": "Worker provider id from `read_work_models.workers`; requires `model`." },
                    "model": { "type": "string", "description": "Worker model id from `read_work_models.workers`; requires `provider`." },
                    "tasks": {
                        "type": "array",
                        "description": "Several independent tasks in one call. In parallel mode tasks sharing a sub_agent_id are split across cloned instances of its class and start together; in serial mode they stay FIFO on the same instance. Use this instead of one dispatch per task or creating an instance per task.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "sub_agent_id": { "type": "number", "description": "Target instance id." },
                                "task": { "type": "string", "description": "One precise, brief task, same shape as a single task: goal and proportional depth; conditions and constraints from chat/memory; related task_id; exact file paths. Keep casual checks brief. Do not add verify-again, cross-check or test-plan requirements unless the user asked. For code work give the repo or path, the symptom or desired behaviour and any constraints, not step-by-step instructions. Put every part of a multi-part request into the task. Never give two parallel tasks the same file to edit." },
                                "provider": { "type": "string", "description": "Worker provider id from `read_work_models.workers`; requires `model`." },
                                "model": { "type": "string", "description": "Worker model id from `read_work_models.workers`; requires `provider`." }
                            },
                            "required": ["sub_agent_id", "task"]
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
                // The worker now runs on its own (or the wait already produced
                // its report). Do not start another model call.
                outcome.conclude_turn = true;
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
            "Send a message to a sub-agent, continue an interrupted task or interrupt its current task. To revise a task that is still running, queued, interrupted or already completed (change the goal, method, skill, model or redo it), send it a message here with its `task_id`; the same task, child session and directory continue. Never interrupt and dispatch a replacement task just to change it. With a live loop the message is delivered immediately: a working worker picks it up at its next step, a sleeping one at its next turn. With no live loop, an interrupted or waiting task is reopened on the same task id, child session and task directory; so is a completed task when you pass its `task_id` (use this to revise its output in place). Without a `task_id`, a completed latest task becomes a fresh dispatched task. `action: interrupt` stops the running task the way the General setting says (tell it to wrap up or stop immediately); use it only when the user explicitly wants the task stopped.",
            json!({
                "type": "object",
                "properties": {
                    "sub_agent_id": { "type": "number", "description": "Target instance id." },
                    "task_id": { "type": "number", "description": "Optional task id to continue or revise. Pass it whenever the user revises a task, including one that already finished (running, queued, interrupted, waiting or completed). Omit it only when the latest task is the interrupted one being continued; otherwise new work is dispatched." },
                    "action": {
                        "type": "string",
                        "enum": ["interrupt"],
                        "description": "interrupt the current task; message is ignored. Use only when the user asks to stop, never to revise or retarget a task."
                    },
                    "message": { "type": "string", "description": "What the user wants next and the target depth, in plain language. To revise a live task, state the changed goal, method, skill or model and tell the worker to adjust in place, keeping unfinished useful work. Deepen one step at a time around the user's follow-up rather than jumping to a full report unless asked. Note: if you omit task_id and the instance's latest task already completed, this starts a fresh worker session (passing the completed task's task_id instead continues that task's own session) — include a brief 1-sentence baseline of the subject and prior finding, plus that task_id and any presented / summary.files paths to reuse, so the follow-up is self-contained. When revising an earlier output, tell the worker to edit those files in place at the same paths instead of creating a copy or a new version. Do not include shell steps or instructions to store notes in a file. Required unless action is interrupt." }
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
        // Delivery is always immediate; an older `mode` argument is ignored so
        // a stale prompt cannot turn it back into a queued message.
        match self
            .backend
            .send_subagent(sub_agent_id, task_id, message, "now")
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

    struct StubBackend;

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
            let cards: Vec<Value> = tasks
                .iter()
                .enumerate()
                .map(|(index, request)| {
                    json!({
                        "taskId": 7 + index as i64,
                        "subAgentId": request.sub_agent_id,
                        "subAgentName": "agent-1",
                        "classId": 1,
                        "className": "worker",
                        "task": request.task,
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
        let schema = DispatchTaskTool::new(Arc::new(StubBackend)).schema();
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
        let single_task = schema.parameters["properties"]["task"]["description"]
            .as_str()
            .unwrap_or_default();
        let batch_task = schema.parameters["properties"]["tasks"]["items"]["properties"]["task"]
            ["description"]
            .as_str()
            .unwrap_or_default();
        assert!(single_task.contains("verify-again"));
        assert!(batch_task.contains("verify-again"));
    }

    #[tokio::test]
    async fn successful_dispatch_concludes_the_turn() {
        let outcome = DispatchTaskTool::new(Arc::new(StubBackend))
            .execute(&ctx(), json!({ "sub_agent_id": 1, "task": "查天气" }))
            .await;
        assert!(!outcome.is_error);
        assert!(outcome.conclude_turn);
        let meta = outcome.meta.unwrap();
        assert_eq!(meta["taskCard"]["taskId"], 7);
        assert_eq!(meta["taskCards"][0]["taskId"], 7);
    }

    #[tokio::test]
    async fn a_batch_dispatch_returns_every_card() {
        let outcome = DispatchTaskTool::new(Arc::new(StubBackend))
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
        let outcome = DispatchTaskTool::new(Arc::new(StubBackend))
            .execute(&ctx(), json!({ "tasks": [{ "sub_agent_id": 1 }] }))
            .await;
        assert!(outcome.is_error);
        assert!(!outcome.conclude_turn);
    }

    #[tokio::test]
    async fn successful_send_concludes_the_turn() {
        let outcome = SendSubagentTool::new(Arc::new(StubBackend))
            .execute(&ctx(), json!({ "sub_agent_id": 1, "message": "继续" }))
            .await;
        assert!(!outcome.is_error);
        assert!(outcome.conclude_turn);
    }

    #[tokio::test]
    async fn a_task_id_is_forwarded_for_continue() {
        let outcome = SendSubagentTool::new(Arc::new(StubBackend))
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
        let outcome = SendSubagentTool::new(Arc::new(StubBackend))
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
        let outcome = SendSubagentTool::new(Arc::new(StubBackend))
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
        let agent_class = AgentClassTool::new(Arc::new(StubBackend))
            .schema()
            .parameters
            .to_string();
        assert!(agent_class.contains("depth-neutral"));

        let dispatch = DispatchTaskTool::new(Arc::new(StubBackend)).schema();
        let dispatch_args = dispatch.parameters.to_string();
        assert!(dispatch_args.contains("proportional depth"));
        assert!(dispatch_args.contains("2-4 sentence"));
        assert!(dispatch_args.contains("reserve structured reports for explicit report requests"));
        assert!(dispatch_args.contains("relates to a prior task"));
        assert!(dispatch_args.contains("task_id"));
        assert!(dispatch_args.contains("presented / summary.files paths to reuse"));
        assert!(!dispatch_args.contains("workspace paths or a markdown file"));

        let send = SendSubagentTool::new(Arc::new(StubBackend)).schema();
        let message = send.parameters["properties"]["message"]["description"]
            .as_str()
            .unwrap_or_default();
        assert!(message.contains("Deepen one step at a time"));
        assert!(message.contains("starts a fresh worker session"));
        assert!(message.contains("prior finding"));
        assert!(message.contains("task_id"));
        assert!(message.contains("presented / summary.files paths to reuse"));
        assert!(!message.contains("workspace paths or instructions"));
        assert!(send
            .description
            .contains("Never interrupt and dispatch a replacement"));
        let action = send.parameters["properties"]["action"]["description"]
            .as_str()
            .unwrap_or_default();
        assert!(action.contains("never to revise"));
    }

    #[tokio::test]
    async fn argument_errors_keep_the_lead_turning() {
        let dispatch = DispatchTaskTool::new(Arc::new(StubBackend))
            .execute(&ctx(), json!({ "sub_agent_id": 1 }))
            .await;
        assert!(dispatch.is_error);
        assert!(!dispatch.conclude_turn);

        let missing_message = SendSubagentTool::new(Arc::new(StubBackend))
            .execute(&ctx(), json!({ "sub_agent_id": 1 }))
            .await;
        assert!(missing_message.is_error);
        assert!(!missing_message.conclude_turn);
    }
}
