//! Extra tools owned by this app. The file/shell tools come from `rpi-tools`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::Utc;
use rpi_agent::types::{AgentToolResult, TextContentOrImage, ToolResultPartial};
use rpi_agent::{AgentError, AgentTool};
use rpi_ai::types::{Schema, Tool};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::{broadcast, oneshot};
use tokio_util::sync::CancellationToken;

use crate::events::{ChatEvent, QuestionAnswer, QuestionSpec};
use crate::mcp::McpManager;
use crate::schedule::{ScheduleRecord, ScheduleStore, ONLY_TARGET};

pub type EventSender = broadcast::Sender<ChatEvent>;

/// Pending `ask_user_question` calls, keyed by request id. The tool waits on
/// the receiver; `answer_question` removes and wakes it.
pub type QuestionRegistry = Arc<Mutex<HashMap<String, oneshot::Sender<Vec<QuestionAnswer>>>>>;

fn schedule_schema(name: &str, description: &str, parameters: Value) -> Tool {
    Tool {
        name: name.to_string(),
        description: description.to_string(),
        parameters: Schema::new(parameters),
        constrained_sampling: None,
    }
}

fn text_result(text: impl Into<String>, details: Value) -> AgentToolResult {
    AgentToolResult {
        content: vec![TextContentOrImage::text(text)],
        details,
        usage: None,
        added_tool_names: Vec::new(),
        terminate: false,
    }
}

fn record_json(record: &ScheduleRecord) -> Value {
    serde_json::to_value(record).unwrap_or(Value::Null)
}

fn require_string(value: Option<&str>, name: &str) -> Result<String, AgentError> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
        .ok_or_else(|| AgentError::Validation(format!("{name} is required")))
}

fn mcp_text(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

// ---------------------------------------------------------------------------
// ask_user_question
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct AskInput {
    #[serde(default)]
    questions: Vec<QuestionSpec>,
}

/// Blocks the current tool call until the composer answers one or more
/// questions. A skipped question comes back as an empty `selected` list.
pub struct AskUserQuestionTool {
    schema: Tool,
    events: EventSender,
    questions: QuestionRegistry,
}

impl AskUserQuestionTool {
    pub fn new(events: EventSender, questions: QuestionRegistry) -> Arc<dyn AgentTool> {
        Arc::new(Self {
            schema: schedule_schema(
                "ask_user_question",
                "Ask the user to choose between options or type a short answer. \
                 This blocks the run until the composer submits the answers. \
                 Use it for a decision or a detail only the user can supply; \
                 do not ask for facts you can find in the workspace. \
                 A skipped question returns an empty `selected` list.",
                json!({
                    "type": "object",
                    "properties": {
                        "questions": {
                            "type": "array",
                            "minItems": 1,
                            "description": "One or more questions shown together in the composer",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "id": { "type": "string", "description": "Stable id used in the answer payload" },
                                    "question": { "type": "string", "description": "The full question text" },
                                    "header": { "type": "string", "description": "Short eyebrow, e.g. 确认城市" },
                                    "options": {
                                        "type": "array",
                                        "items": {
                                            "type": "object",
                                            "properties": {
                                                "label": { "type": "string" },
                                                "description": { "type": "string" }
                                            },
                                            "required": ["label"]
                                        }
                                    },
                                    "multi_select": { "type": "boolean", "description": "Allow more than one option" }
                                },
                                "required": ["id", "question"]
                            }
                        }
                    },
                    "required": ["questions"]
                }),
            ),
            events,
            questions,
        })
    }
}

#[async_trait]
impl AgentTool for AskUserQuestionTool {
    fn schema(&self) -> &Tool {
        &self.schema
    }

    fn label(&self) -> &str {
        "ask_user_question"
    }

    async fn execute(
        &self,
        _tool_call_id: &str,
        params: Value,
        signal: CancellationToken,
        _on_update: Arc<dyn Fn(ToolResultPartial) + Send + Sync>,
    ) -> Result<AgentToolResult, AgentError> {
        let input: AskInput = serde_json::from_value(params)
            .map_err(|e| AgentError::Validation(format!("ask_user_question input invalid: {e}")))?;
        if input.questions.is_empty() {
            return Err(AgentError::Validation(
                "ask_user_question needs at least one question".into(),
            ));
        }

        let mut questions = input.questions;
        for (index, question) in questions.iter_mut().enumerate() {
            question.question = question.question.trim().to_string();
            if question.question.is_empty() {
                return Err(AgentError::Validation(format!(
                    "question {} is empty",
                    index + 1
                )));
            }
            if question.id.trim().is_empty() {
                question.id = format!("q{}", index + 1);
            }
        }

        let request_id = uuid::Uuid::new_v4().to_string();
        let (sender, receiver) = oneshot::channel();
        self.questions
            .lock()
            .expect("questions lock")
            .insert(request_id.clone(), sender);
        let _ = self.events.send(ChatEvent::QuestionAsk {
            request_id: request_id.clone(),
            questions: questions.clone(),
        });

        let answers = tokio::select! {
            result = receiver => match result {
                Ok(answers) => answers,
                Err(_) => {
                    self.questions
                        .lock()
                        .expect("questions lock")
                        .remove(&request_id);
                    return Err(AgentError::Tool("提问已取消".into()));
                }
            },
            _ = signal.cancelled() => {
                self.questions
                    .lock()
                    .expect("questions lock")
                    .remove(&request_id);
                return Err(AgentError::Abort);
            }
        };
        self.questions
            .lock()
            .expect("questions lock")
            .remove(&request_id);

        // Keep one answer per question, even when the card skipped some.
        let normalized = questions
            .iter()
            .map(|question| QuestionAnswer {
                id: question.id.clone(),
                selected: answers
                    .iter()
                    .find(|answer| answer.id == question.id)
                    .map(|answer| answer.selected.clone())
                    .unwrap_or_default(),
            })
            .collect::<Vec<_>>();
        let payload = json!({ "answers": normalized });
        let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
        Ok(text_result(text, payload))
    }
}

// ---------------------------------------------------------------------------
// schedule_create
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct CreateInput {
    title: Option<String>,
    prompt: Option<String>,
    rrule: Option<String>,
    target: Option<String>,
}

pub struct ScheduleCreateTool {
    schema: Tool,
    store: ScheduleStore,
    events: EventSender,
}

impl ScheduleCreateTool {
    pub fn new(store: ScheduleStore, events: EventSender) -> Arc<dyn AgentTool> {
        Arc::new(Self {
            schema: schedule_schema(
                "schedule_create",
                "Create an automation task (a reminder) in THIS conversation. \
                 Call it only when the user explicitly asks for a reminder or a recurring task. \
                 `rrule` must be exactly two lines: a DTSTART line followed by a RRULE line. \
                 Use `DTSTART:YYYYMMDDTHHMMSSZ` for UTC or `DTSTART;TZID=Asia/Shanghai:YYYYMMDDTHHMMSS` for local time. \
                 A one-time reminder is `RRULE:FREQ=DAILY;COUNT=1`. Repeat rules may use MINUTELY/HOURLY/DAILY/WEEKLY/MONTHLY/YEARLY, \
                 INTERVAL, WKST, BYSECOND (single value), BYMINUTE, BYHOUR, BYDAY, BYMONTHDAY, BYYEARDAY, BYWEEKNO, BYMONTH, BYSETPOS. \
                 `target` must be `this_session`; other targets are rejected because this app has only one conversation. \
                 `prompt` is the instruction delivered when the reminder fires.",
                json!({
                    "type": "object",
                    "properties": {
                        "title": { "type": "string", "description": "Short task title, e.g. 喝水提醒" },
                        "prompt": { "type": "string", "description": "Instruction delivered to this conversation when due" },
                        "rrule": { "type": "string", "description": "Two lines: DTSTART... then RRULE:..." },
                        "target": { "type": "string", "description": "Must be this_session; new/new_once are rejected in this single-conversation app" }
                    },
                    "required": ["title", "prompt", "rrule"]
                }),
            ),
            store,
            events,
        })
    }
}

#[async_trait]
impl AgentTool for ScheduleCreateTool {
    fn schema(&self) -> &Tool {
        &self.schema
    }

    fn label(&self) -> &str {
        "schedule_create"
    }

    async fn execute(
        &self,
        _tool_call_id: &str,
        params: Value,
        _signal: CancellationToken,
        _on_update: Arc<dyn Fn(ToolResultPartial) + Send + Sync>,
    ) -> Result<AgentToolResult, AgentError> {
        let input: CreateInput = serde_json::from_value(params)
            .map_err(|e| AgentError::Validation(format!("schedule_create input invalid: {e}")))?;
        let title = require_string(input.title.as_deref(), "title")?;
        let prompt = require_string(input.prompt.as_deref(), "prompt")?;
        let rrule = require_string(input.rrule.as_deref(), "rrule")?;
        let target = input.target.as_deref().unwrap_or(ONLY_TARGET);
        let record = self
            .store
            .create(&title, &prompt, &rrule, target, Utc::now())
            .map_err(AgentError::Validation)?;
        let _ = self.events.send(ChatEvent::ScheduleCreated {
            schedule: record_json(&record),
        });
        let text = format!(
            "Created automation task「{}」 ({}). Next: {}",
            record.title,
            record.frequency,
            record
                .next_datetime()
                .map(|d| d.to_rfc3339())
                .unwrap_or_else(|| "none".into())
        );
        Ok(text_result(
            text,
            json!({ "schedule": record_json(&record) }),
        ))
    }
}

// ---------------------------------------------------------------------------
// schedule_list
// ---------------------------------------------------------------------------

pub struct ScheduleListTool {
    schema: Tool,
    store: ScheduleStore,
}

impl ScheduleListTool {
    pub fn new(store: ScheduleStore) -> Arc<dyn AgentTool> {
        Arc::new(Self {
            schema: schedule_schema(
                "schedule_list",
                "List every automation task stored in this conversation.",
                json!({ "type": "object", "properties": {} }),
            ),
            store,
        })
    }
}

#[async_trait]
impl AgentTool for ScheduleListTool {
    fn schema(&self) -> &Tool {
        &self.schema
    }

    fn label(&self) -> &str {
        "schedule_list"
    }

    async fn execute(
        &self,
        _tool_call_id: &str,
        _params: Value,
        _signal: CancellationToken,
        _on_update: Arc<dyn Fn(ToolResultPartial) + Send + Sync>,
    ) -> Result<AgentToolResult, AgentError> {
        let schedules = self.store.list();
        let text = if schedules.is_empty() {
            "0 个自动化任务".to_string()
        } else {
            schedules
                .iter()
                .map(|record| {
                    format!(
                        "- {} ({}) next {}",
                        record.title,
                        record.frequency,
                        record
                            .next_datetime()
                            .map(|d| d.to_rfc3339())
                            .unwrap_or_else(|| "none".into())
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let json = schedules.iter().map(record_json).collect::<Vec<_>>();
        Ok(text_result(text, json!({ "schedules": json })))
    }
}

// ---------------------------------------------------------------------------
// schedule_view
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct ViewInput {
    id: String,
}

pub struct ScheduleViewTool {
    schema: Tool,
    store: ScheduleStore,
}

impl ScheduleViewTool {
    pub fn new(store: ScheduleStore) -> Arc<dyn AgentTool> {
        Arc::new(Self {
            schema: schedule_schema(
                "schedule_view",
                "Show one automation task by id, including its RRULE and next occurrence.",
                json!({
                    "type": "object",
                    "properties": { "id": { "type": "string" } },
                    "required": ["id"]
                }),
            ),
            store,
        })
    }
}

#[async_trait]
impl AgentTool for ScheduleViewTool {
    fn schema(&self) -> &Tool {
        &self.schema
    }

    fn label(&self) -> &str {
        "schedule_view"
    }

    async fn execute(
        &self,
        _tool_call_id: &str,
        params: Value,
        _signal: CancellationToken,
        _on_update: Arc<dyn Fn(ToolResultPartial) + Send + Sync>,
    ) -> Result<AgentToolResult, AgentError> {
        let input: ViewInput = serde_json::from_value(params)
            .map_err(|e| AgentError::Validation(format!("schedule_view input invalid: {e}")))?;
        let record = self
            .store
            .get(&input.id)
            .ok_or_else(|| AgentError::Validation(format!("schedule not found: {}", input.id)))?;
        let text = format!(
            "Title: {}\nFrequency: {}\nNext: {}\nTarget: {}\nPrompt: {}\nRRULE:\n{}",
            record.title,
            record.frequency,
            record
                .next_datetime()
                .map(|d| d.to_rfc3339())
                .unwrap_or_else(|| "none".into()),
            record.target,
            record.prompt,
            record.rrule
        );
        Ok(text_result(
            text,
            json!({ "schedule": record_json(&record) }),
        ))
    }
}

// ---------------------------------------------------------------------------
// schedule_edit
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct EditInput {
    id: String,
    title: Option<String>,
    prompt: Option<String>,
    rrule: Option<String>,
    target: Option<String>,
}

pub struct ScheduleEditTool {
    schema: Tool,
    store: ScheduleStore,
    events: EventSender,
}

impl ScheduleEditTool {
    pub fn new(store: ScheduleStore, events: EventSender) -> Arc<dyn AgentTool> {
        Arc::new(Self {
            schema: schedule_schema(
                "schedule_edit",
                "Update an automation task by id. Call it only when the user explicitly asks to change a task. \
                 Only supplied fields change; a new `rrule` is revalidated and the next occurrence is recomputed.",
                json!({
                    "type": "object",
                    "properties": {
                        "id": { "type": "string" },
                        "title": { "type": "string" },
                        "prompt": { "type": "string" },
                        "rrule": { "type": "string", "description": "Two lines: DTSTART... then RRULE:..." },
                        "target": { "type": "string", "description": "Must be this_session" }
                    },
                    "required": ["id"]
                }),
            ),
            store,
            events,
        })
    }
}

#[async_trait]
impl AgentTool for ScheduleEditTool {
    fn schema(&self) -> &Tool {
        &self.schema
    }

    fn label(&self) -> &str {
        "schedule_edit"
    }

    async fn execute(
        &self,
        _tool_call_id: &str,
        params: Value,
        _signal: CancellationToken,
        _on_update: Arc<dyn Fn(ToolResultPartial) + Send + Sync>,
    ) -> Result<AgentToolResult, AgentError> {
        let input: EditInput = serde_json::from_value(params)
            .map_err(|e| AgentError::Validation(format!("schedule_edit input invalid: {e}")))?;
        let record = self
            .store
            .edit(
                &input.id,
                input.title.as_deref(),
                input.prompt.as_deref(),
                input.rrule.as_deref(),
                input.target.as_deref(),
                Utc::now(),
            )
            .map_err(AgentError::Validation)?;
        let _ = self.events.send(ChatEvent::ScheduleCreated {
            schedule: record_json(&record),
        });
        let text = format!(
            "Updated automation task「{}」 ({}). Next: {}",
            record.title,
            record.frequency,
            record
                .next_datetime()
                .map(|d| d.to_rfc3339())
                .unwrap_or_else(|| "none".into())
        );
        Ok(text_result(
            text,
            json!({ "schedule": record_json(&record) }),
        ))
    }
}

// ---------------------------------------------------------------------------
// MCP tools
// ---------------------------------------------------------------------------

pub struct McpListTool {
    schema: Tool,
    mcp: McpManager,
}

impl McpListTool {
    pub fn new(mcp: McpManager) -> Arc<dyn AgentTool> {
        Arc::new(Self {
            schema: schedule_schema(
                "mcp_list",
                "Discover MCP servers and the tools they expose. \
                 Configuration is read from XGRASS_MCP_CONFIG / RPI_MCP_CONFIG, .rpi/mcp.json in the workspace, \
                 or ~/.rpi/agent/mcp.json. Call this before mcp_call unless the user already named a tool.",
                json!({
                    "type": "object",
                    "properties": {
                        "server": { "type": "string", "description": "Configured MCP server name" },
                        "url": { "type": "string", "description": "Streamable HTTP MCP endpoint" },
                        "configPath": { "type": "string", "description": "Explicit mcp.json path" },
                        "action": { "type": "string", "enum": ["list", "close"], "description": "list (default) or close a connection" }
                    }
                }),
            ),
            mcp,
        })
    }
}

#[async_trait]
impl AgentTool for McpListTool {
    fn schema(&self) -> &Tool {
        &self.schema
    }

    fn label(&self) -> &str {
        "mcp_list"
    }

    async fn execute(
        &self,
        _tool_call_id: &str,
        params: Value,
        _signal: CancellationToken,
        _on_update: Arc<dyn Fn(ToolResultPartial) + Send + Sync>,
    ) -> Result<AgentToolResult, AgentError> {
        let value = self
            .mcp
            .list(params)
            .await
            .map_err(AgentError::Validation)?;
        Ok(text_result(mcp_text(&value), json!({ "mcp": value })))
    }
}

pub struct McpCallTool {
    schema: Tool,
    mcp: McpManager,
}

impl McpCallTool {
    pub fn new(mcp: McpManager) -> Arc<dyn AgentTool> {
        Arc::new(Self {
            schema: schedule_schema(
                "mcp_call",
                "Call one tool exposed by an MCP server. Discover it with mcp_list first unless the user \
                 already named it. `arguments` is the JSON object the MCP tool expects.",
                json!({
                    "type": "object",
                    "properties": {
                        "server": { "type": "string", "description": "Configured MCP server name" },
                        "url": { "type": "string", "description": "Streamable HTTP MCP endpoint" },
                        "configPath": { "type": "string", "description": "Explicit mcp.json path" },
                        "tool": { "type": "string", "description": "MCP tool name" },
                        "arguments": { "type": "object", "description": "Tool arguments" },
                        "timeoutSeconds": { "type": "integer", "minimum": 1, "maximum": 300 }
                    },
                    "required": ["tool"]
                }),
            ),
            mcp,
        })
    }
}

#[async_trait]
impl AgentTool for McpCallTool {
    fn schema(&self) -> &Tool {
        &self.schema
    }

    fn label(&self) -> &str {
        "mcp_call"
    }

    async fn execute(
        &self,
        _tool_call_id: &str,
        params: Value,
        _signal: CancellationToken,
        _on_update: Arc<dyn Fn(ToolResultPartial) + Send + Sync>,
    ) -> Result<AgentToolResult, AgentError> {
        let value = self
            .mcp
            .call(params)
            .await
            .map_err(AgentError::Validation)?;
        Ok(text_result(mcp_text(&value), json!({ "mcp": value })))
    }
}

pub struct McpResourceTool {
    schema: Tool,
    mcp: McpManager,
}
impl McpResourceTool {
    pub fn new(mcp: McpManager) -> Arc<dyn AgentTool> {
        Arc::new(Self {
            schema: schedule_schema(
                "mcp_resource",
                "List, read, subscribe or unsubscribe an MCP resource. Start with action=list, then use \
                 action=read with a uri.",
                json!({
                    "type": "object",
                    "properties": {
                        "server": { "type": "string" },
                        "url": { "type": "string" },
                        "configPath": { "type": "string" },
                        "action": { "type": "string", "enum": ["list", "read", "subscribe", "unsubscribe"] },
                        "uri": { "type": "string" }
                    }
                }),
            ),
            mcp,
        })
    }
}

#[async_trait]
impl AgentTool for McpResourceTool {
    fn schema(&self) -> &Tool {
        &self.schema
    }

    fn label(&self) -> &str {
        "mcp_resource"
    }

    async fn execute(
        &self,
        _tool_call_id: &str,
        params: Value,
        _signal: CancellationToken,
        _on_update: Arc<dyn Fn(ToolResultPartial) + Send + Sync>,
    ) -> Result<AgentToolResult, AgentError> {
        let value = self
            .mcp
            .resource(params)
            .await
            .map_err(AgentError::Validation)?;
        Ok(text_result(mcp_text(&value), json!({ "mcp": value })))
    }
}

// ---------------------------------------------------------------------------
// Escalation-aware schema wrapper
// ---------------------------------------------------------------------------

/// Adds the two DSH escalation arguments to a sandboxed tool's schema. The
/// `before_tool_call` hook strips them before execution; the model only sends
/// them after the sandbox refused a call.
pub struct EscalatingTool {
    inner: Arc<dyn AgentTool>,
    schema: Tool,
}

impl EscalatingTool {
    pub fn wrap(inner: Arc<dyn AgentTool>) -> Arc<dyn AgentTool> {
        let mut schema = inner.schema().clone();
        if let Value::Object(root) = &mut schema.parameters.0 {
            if let Some(Value::Object(properties)) =
                root.get_mut("properties").filter(|value| value.is_object())
            {
                properties.insert(
                    "sandbox_permissions".into(),
                    json!({
                        "type": "string",
                        "description": "Only after the sandbox denied a call: `danger-full-access` \
                                        asks the user to approve this single call outside the \
                                        policy. Omit for normal calls."
                    }),
                );
                properties.insert(
                    "justification".into(),
                    json!({
                        "type": "string",
                        "description": "One sentence explaining why this call needs to leave the \
                                        current sandbox policy. Required with sandbox_permissions."
                    }),
                );
            }
        }
        Arc::new(Self { inner, schema })
    }
}

#[async_trait]
impl AgentTool for EscalatingTool {
    fn schema(&self) -> &Tool {
        &self.schema
    }

    fn label(&self) -> &str {
        self.inner.label()
    }

    fn execution_mode(&self) -> rpi_agent::types::ToolExecutionMode {
        self.inner.execution_mode()
    }

    fn prepare_arguments(&self, args: Value) -> Result<Value, AgentError> {
        self.inner.prepare_arguments(args)
    }

    async fn execute(
        &self,
        tool_call_id: &str,
        params: Value,
        signal: CancellationToken,
        on_update: Arc<dyn Fn(ToolResultPartial) + Send + Sync>,
    ) -> Result<AgentToolResult, AgentError> {
        self.inner
            .execute(tool_call_id, params, signal, on_update)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("xgrass-tools-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn escalation_wrapper_adds_the_escalation_arguments_to_a_tool_schema() {
        let dir = temp_dir();
        let db = crate::db::Db::open(&dir.join("xgrass.db")).unwrap();
        let store = ScheduleStore::load(&db).unwrap();
        let tool = EscalatingTool::wrap(ScheduleListTool::new(store));
        let schema = tool.schema();
        assert!(schema.parameters.0["properties"]["sandbox_permissions"].is_object());
        assert!(schema.parameters.0["properties"]["justification"].is_object());
        // Delegation keeps the wrapped tool's identity.
        assert_eq!(tool.label(), "schedule_list");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn schedule_create_persists_and_reports_a_card() {
        let dir = temp_dir();
        let db = crate::db::Db::open(&dir.join("xgrass.db")).unwrap();
        let store = ScheduleStore::load(&db).unwrap();
        let (tx, mut rx) = broadcast::channel(8);
        let tool = ScheduleCreateTool::new(store.clone(), tx);
        let args = json!({
            "title": "喝水提醒",
            "prompt": "喝一杯水",
            "rrule": "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=1",
            "target": "this_session"
        });
        let result = tool
            .execute("call-1", args, CancellationToken::new(), Arc::new(|_| {}))
            .await
            .unwrap();
        assert_eq!(store.list().len(), 1);
        assert!(result.details["schedule"]["id"].is_string());
        let event = rx.recv().await.unwrap();
        assert!(matches!(event, ChatEvent::ScheduleCreated { .. }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn ask_user_question_blocks_then_returns_the_selected_answers() {
        let (tx, mut rx) = broadcast::channel(8);
        let registry: QuestionRegistry = Arc::new(Mutex::new(HashMap::new()));
        let tool = AskUserQuestionTool::new(tx, registry.clone());
        let args = json!({
            "questions": [{
                "id": "q1",
                "question": "去哪个城市？",
                "header": "确认城市",
                "options": [{ "label": "北京" }, { "label": "上海", "description": "南方" }]
            }]
        });
        let call = tokio::spawn(async move {
            tool.execute("call-ask", args, CancellationToken::new(), Arc::new(|_| {}))
                .await
        });

        let request_id = match rx.recv().await.unwrap() {
            ChatEvent::QuestionAsk {
                request_id,
                questions,
            } => {
                assert_eq!(questions.len(), 1);
                assert_eq!(questions[0].header, "确认城市");
                request_id
            }
            other => panic!("expected QuestionAsk, got {other:?}"),
        };
        let sender = registry
            .lock()
            .expect("questions lock")
            .remove(&request_id)
            .unwrap();
        sender
            .send(vec![QuestionAnswer {
                id: "q1".into(),
                selected: vec!["北京".into()],
            }])
            .unwrap();

        let result = call.await.unwrap().unwrap();
        assert_eq!(result.details["answers"][0]["id"], "q1");
        assert_eq!(result.details["answers"][0]["selected"][0], "北京");
    }

    #[tokio::test]
    async fn ask_user_question_fills_skipped_questions_with_empty_answers() {
        let (tx, mut rx) = broadcast::channel(8);
        let registry: QuestionRegistry = Arc::new(Mutex::new(HashMap::new()));
        let tool = AskUserQuestionTool::new(tx, registry.clone());
        let call = tokio::spawn(async move {
            tool.execute(
                "call-skip",
                json!({
                    "questions": [{ "id": "q1", "question": "继续吗？", "header": "确认" }]
                }),
                CancellationToken::new(),
                Arc::new(|_| {}),
            )
            .await
        });

        let request_id = match rx.recv().await.unwrap() {
            ChatEvent::QuestionAsk { request_id, .. } => request_id,
            other => panic!("expected QuestionAsk, got {other:?}"),
        };
        let sender = registry
            .lock()
            .expect("questions lock")
            .remove(&request_id)
            .unwrap();
        sender.send(Vec::new()).unwrap();

        let result = call.await.unwrap().unwrap();
        assert_eq!(result.details["answers"][0]["id"], "q1");
        assert_eq!(
            result.details["answers"][0]["selected"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
    }

    #[tokio::test]
    async fn ask_user_question_cancel_returns_a_tool_error() {
        let (tx, mut rx) = broadcast::channel(8);
        let registry: QuestionRegistry = Arc::new(Mutex::new(HashMap::new()));
        let tool = AskUserQuestionTool::new(tx, registry.clone());
        let call = tokio::spawn(async move {
            tool.execute(
                "call-cancel",
                json!({ "questions": [{ "id": "q1", "question": "继续吗？" }] }),
                CancellationToken::new(),
                Arc::new(|_| {}),
            )
            .await
        });

        let request_id = match rx.recv().await.unwrap() {
            ChatEvent::QuestionAsk { request_id, .. } => request_id,
            other => panic!("expected QuestionAsk, got {other:?}"),
        };
        drop(
            registry
                .lock()
                .expect("questions lock")
                .remove(&request_id)
                .unwrap(),
        );

        let result = call.await.unwrap();
        match result {
            Err(AgentError::Tool(message)) => assert!(message.contains("取消")),
            other => panic!("expected a cancelled tool error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn schedule_create_rejects_unsupported_targets() {
        let dir = temp_dir();
        let db = crate::db::Db::open(&dir.join("xgrass.db")).unwrap();
        let store = ScheduleStore::load(&db).unwrap();
        let (tx, _rx) = broadcast::channel(8);
        let tool = ScheduleCreateTool::new(store, tx);
        let result = tool
            .execute(
                "call-2",
                json!({
                    "title": "x",
                    "prompt": "x",
                    "rrule": "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY",
                    "target": "new"
                }),
                CancellationToken::new(),
                Arc::new(|_| {}),
            )
            .await;
        assert!(result.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
