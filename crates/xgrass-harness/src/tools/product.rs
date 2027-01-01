//! Product tools: skill, ask_user_question, schedules, web.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::llm::ToolSchema;
use crate::tool::{Tool, ToolContext, ToolOutcome};

/// UI-backed question service.
#[async_trait]
pub trait QuestionAsker: Send + Sync {
    /// Ask the user and return the answers payload.
    async fn ask(&self, questions: Value) -> Result<Value, String>;
}

/// `ask_user_question` tool.
pub struct AskUserQuestionTool {
    asker: Arc<dyn QuestionAsker>,
}

impl AskUserQuestionTool {
    /// Build the tool over the UI question service.
    pub fn new(asker: Arc<dyn QuestionAsker>) -> Self {
        Self { asker }
    }
}

#[async_trait]
impl Tool for AskUserQuestionTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "ask_user_question",
            "Ask the user a concise question when you need confirmation, a choice, or missing information before proceeding. An answer item with empty selected and no custom means the user skipped that question: continue without it, do not ask it again, and do not treat the skip as permission.",
            json!({
                "type": "object",
                "properties": {
                    "questions": {
                        "type": "array",
                        "description": "Questions to ask the user before continuing.",
                        "items": {
                            "type": "object",
                            "additionalProperties": true,
                            "properties": {
                                "id": { "type": "string", "description": "Stable id for this question; echoed in the answer." },
                                "question": { "type": "string", "description": "The specific question to ask the user." },
                                "header": { "type": "string", "description": "Optional short heading for the question, such as \"Confirm\" or \"Choose Mode\"." },
                                "options": {
                                    "type": "array",
                                    "description": "Optional choices to show the user. If you recommend one, put it first and append \"(Recommended)\" to that label.",
                                    "items": {
                                        "type": "object",
                                        "additionalProperties": true,
                                        "properties": {
                                            "label": { "type": "string", "description": "Short user-facing option label." },
                                            "description": { "type": "string", "description": "One sentence explaining the tradeoff or impact." }
                                        },
                                        "required": ["label"]
                                    }
                                },
                                "multi_select": { "type": "boolean", "description": "Whether the user may select more than one option. Defaults to false." }
                            },
                            "required": ["id", "question"]
                        }
                    }
                },
                "required": ["questions"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(questions) = args.get("questions").and_then(Value::as_array) else {
            return ToolOutcome::failure(
                "ask_user_question",
                "INVALID_ARGUMENTS",
                "questions must be a non-empty array",
            );
        };
        if questions.is_empty() {
            return ToolOutcome::failure(
                "ask_user_question",
                "INVALID_ARGUMENTS",
                "questions must be a non-empty array",
            );
        }
        for question in questions {
            if question.get("id").and_then(Value::as_str).is_none()
                || question.get("question").and_then(Value::as_str).is_none()
            {
                return ToolOutcome::failure(
                    "ask_user_question",
                    "INVALID_ARGUMENTS",
                    "every question requires id and question",
                );
            }
        }
        match self.asker.ask(Value::Array(questions.clone())).await {
            Ok(answer) => {
                let relayed = answer
                    .get("relayed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let mut outcome = ToolOutcome::success(
                    serde_json::to_string_pretty(&answer).unwrap_or_else(|_| "{}".into()),
                );
                // A relayed worker question is already answered for the worker
                // by the bridge; the lead must not start another model call.
                // Lead-originated questions stay open so the lead can dispatch
                // with the answer.
                outcome.conclude_turn = relayed;
                outcome
            }
            Err(message) if message == "NO_SUBAGENT_QUESTION" => {
                ToolOutcome::failure("ask_user_question", "NO_SUBAGENT_QUESTION", message)
            }
            Err(message) => ToolOutcome::failure("ask_user_question", "QUESTION_FAILED", message),
        }
    }
}

/// Schedule persistence behind the four schedule tools.
#[async_trait]
pub trait ScheduleBackend: Send + Sync {
    /// List tasks.
    async fn list(
        &self,
        active: Option<bool>,
        limit: Option<u64>,
        offset: Option<u64>,
    ) -> Result<Value, String>;
    /// View one task.
    async fn view(&self, id: &str) -> Result<Value, String>;
    /// Create one task.
    async fn create(&self, args: Value) -> Result<Value, String>;
    /// Update, pause, resume, or delete one task.
    async fn edit(&self, args: Value) -> Result<Value, String>;
}

/// `schedule_create` tool.
pub struct ScheduleCreateTool {
    backend: Arc<dyn ScheduleBackend>,
}

/// `schedule_list` tool.
pub struct ScheduleListTool {
    backend: Arc<dyn ScheduleBackend>,
}

/// `schedule_view` tool.
pub struct ScheduleViewTool {
    backend: Arc<dyn ScheduleBackend>,
}

/// `schedule_edit` tool.
pub struct ScheduleEditTool {
    backend: Arc<dyn ScheduleBackend>,
}

impl ScheduleCreateTool {
    pub fn new(backend: Arc<dyn ScheduleBackend>) -> Self {
        Self { backend }
    }
}
impl ScheduleListTool {
    pub fn new(backend: Arc<dyn ScheduleBackend>) -> Self {
        Self { backend }
    }
}
impl ScheduleViewTool {
    pub fn new(backend: Arc<dyn ScheduleBackend>) -> Self {
        Self { backend }
    }
}
impl ScheduleEditTool {
    pub fn new(backend: Arc<dyn ScheduleBackend>) -> Self {
        Self { backend }
    }
}

fn schedule_result(tool: &str, result: Result<Value, String>) -> ToolOutcome {
    match result {
        Ok(value) => {
            let outcome =
                ToolOutcome::success(serde_json::to_string_pretty(&value).unwrap_or_default());
            match schedule_meta(tool, &value) {
                Some(meta) => outcome.with_meta(meta),
                None => outcome,
            }
        }
        Err(message) => ToolOutcome::failure(tool, "SCHEDULE_FAILED", message),
    }
}

/// Presentation metadata that lets the transcript rebuild schedule cards from
/// `tool/result.meta` without parsing the pretty JSON text.
fn schedule_meta(tool: &str, value: &Value) -> Option<Value> {
    match tool {
        "schedule_create" | "schedule_view" => Some(json!({ "schedule": value })),
        // A delete returns `{ "deleted": true }`; only a real record is a card.
        "schedule_edit" if value.get("id").is_some() => Some(json!({ "schedule": value })),
        "schedule_list" => value
            .get("tasks")
            .and_then(Value::as_array)
            .map(|tasks| json!({ "schedules": tasks })),
        _ => None,
    }
}

#[async_trait]
impl Tool for ScheduleCreateTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "schedule_create",
            "Create a scheduled task. At each occurrence of rrule, prompt is delivered to the target session as a scheduled message from the user. The result includes the task id and the next occurrence as scheduledAt in UTC and scheduledAtLocal in the zone of rrule. After downtime, only the latest missed occurrence is delivered. Delivery can repeat after a crash.",
            json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "Task name of at most 120 characters in the user's language: action plus object. Omit timing, status, ids, and bracketed suffixes." },
                    "prompt": { "type": "string", "description": "Instruction delivered at each occurrence." },
                    "rrule": { "type": "string", "description": "Supported RFC 5545 subset: one DTSTART line, a newline, and one RRULE line. DTSTART ends in Z for UTC or carries TZID with an IANA time zone; a fixed offset such as UTC+5 is Etc/GMT-5, with the sign reversed. DTSTART must name an existing local time. A TZID rule keeps local clock time across daylight-saving changes; generated nonexistent local times are skipped, and repeated ones occur once, at the earlier instant. DTSTART may be in the past; delivery starts with the first occurrence after creation. A one-time delivery is RRULE:FREQ=DAILY;COUNT=1. No SECONDLY; BYSECOND takes one value. COUNT is at most 1000; use UNTIL for longer rules. MINUTELY and HOURLY accept no BY parts, so select clock times with DAILY or WEEKLY plus BYHOUR and BYMINUTE. BYMONTHDAY and ordinal BYDAY require MONTHLY or YEARLY; BYYEARDAY and BYWEEKNO require YEARLY. Ordinal BYDAY cannot combine with BYWEEKNO. Each FREQ period allows at most 10080 candidates before BYSETPOS, which accepts at most 31 values. UNTIL is a UTC instant ending in Z. Example: \"DTSTART;TZID=Asia/Singapore:20260901T080000\\nRRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1\"" },
                    "target": { "type": "string", "description": "this_session delivers to this session; new_once delivers to the same new session every time, opened at the first delivery; new opens a different new session for every delivery. New sessions use this session's working directory and preset. With this_session or new_once, a delivery waits until the previous one finishes, and only the latest occurrence that passed meanwhile is delivered. Use this_session for reminders and for follow-ups to this conversation; use new_once or new for independent work, such as a recurring report, and whenever the user asks for a new conversation.", "enum": ["this_session", "new_once", "new"] }
                },
                "required": ["title", "prompt", "rrule", "target"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        for required in ["title", "prompt", "rrule", "target"] {
            if args.get(required).and_then(Value::as_str).is_none() {
                return ToolOutcome::failure(
                    "schedule_create",
                    "INVALID_ARGUMENTS",
                    format!("missing {required}"),
                );
            }
        }
        schedule_result("schedule_create", self.backend.create(args).await)
    }
}

#[async_trait]
impl Tool for ScheduleListTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "schedule_list",
            "List scheduled tasks, including tasks created from other sessions. Active tasks come first, ordered by scheduledAt.",
            json!({
                "type": "object",
                "properties": {
                    "active": { "type": "boolean", "description": "true for active tasks only; false for paused and ended tasks only; omitted for all tasks." },
                    "limit": { "type": "integer", "description": "Page size from 1 to 500; defaults to 100." },
                    "offset": { "type": "integer", "description": "Number of tasks to skip; defaults to 0." }
                }
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let active = args.get("active").and_then(Value::as_bool);
        let limit = args.get("limit").and_then(Value::as_u64);
        let offset = args.get("offset").and_then(Value::as_u64);
        schedule_result(
            "schedule_list",
            self.backend.list(active, limit, offset).await,
        )
    }
}

#[async_trait]
impl Tool for ScheduleViewTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "schedule_view",
            "View one scheduled task by id.",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Task id." }
                },
                "required": ["id"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(id) = args.get("id").and_then(Value::as_str) else {
            return ToolOutcome::failure("schedule_view", "INVALID_ARGUMENTS", "missing id");
        };
        schedule_result("schedule_view", self.backend.view(id).await)
    }
}

#[async_trait]
impl Tool for ScheduleEditTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "schedule_edit",
            "Update, pause, resume, or delete one scheduled task by id. Deleting does not retract queued messages.",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Task id." },
                    "action": { "type": "string", "description": "update applies the provided fields, at least one; delete removes the task.", "enum": ["update", "delete"] },
                    "title": { "type": "string", "description": "Task name of at most 120 characters in the user's language: action plus object. Omit timing, status, ids, and bracketed suffixes." },
                    "prompt": { "type": "string", "description": "New instruction delivered at each occurrence." },
                    "rrule": { "type": "string", "description": "New recurrence in the schedule_create rrule format." },
                    "target": { "type": "string", "description": "Omit to retain the destination and its creation settings. Providing target replaces them; new_once reserves a different Session. New targets capture this Session's working directory and preset. Choices are the same as schedule_create.", "enum": ["this_session", "new_once", "new"] },
                    "active": { "type": "boolean", "description": "false pauses the task; true resumes only if its timing has a future occurrence. Otherwise provide a new rrule." },
                    "expectedUpdatedAt": { "type": "string", "description": "updatedAt from the latest result that returned this task; if the task changed after that result, the result is schedule_conflict and nothing changes." }
                },
                "required": ["id", "action"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        if args.get("id").and_then(Value::as_str).is_none()
            || args.get("action").and_then(Value::as_str).is_none()
        {
            return ToolOutcome::failure(
                "schedule_edit",
                "INVALID_ARGUMENTS",
                "id and action are required",
            );
        }
        schedule_result("schedule_edit", self.backend.edit(args).await)
    }
}

/// One fetched page and the citation entry it registered, when new.
pub struct FetchedPage {
    /// Page text for the model.
    pub text: String,
    /// Catalogue entry for the UI, when the page was registered this turn.
    pub citation: Option<Value>,
}

/// Web search and fetch behind the two web tools.
#[async_trait]
pub trait WebBackend: Send + Sync {
    /// Search one or more queries and return a merged result payload.
    async fn search(&self, queries: Vec<String>) -> Result<Value, String>;
    /// Fetch one URL as decoded text plus its citation entry.
    async fn fetch(&self, url: &str) -> Result<FetchedPage, String>;
}

/// `web_search` tool.
pub struct WebSearchTool {
    backend: Arc<dyn WebBackend>,
}

/// `web_fetch` tool.
pub struct WebFetchTool {
    backend: Arc<dyn WebBackend>,
}

impl WebSearchTool {
    pub fn new(backend: Arc<dyn WebBackend>) -> Self {
        Self { backend }
    }
}
impl WebFetchTool {
    pub fn new(backend: Arc<dyn WebBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Tool for WebSearchTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "web_search",
            "Search the web for current information. Returns an optional summary answer and numbered `[n]` sources. When a list item uses a source, put one merged citation marker after its final punctuation, e.g. `- **Fact**: ... . [1,3]`. Cite only items that use the source, not items without one.",
            json!({
                "type": "object",
                "properties": {
                    "queries": {
                        "type": "array",
                        "description": "1–10 search queries; their results are merged.",
                        "items": { "type": "string" }
                    }
                },
                "required": ["queries"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(queries) = args.get("queries").and_then(Value::as_array) else {
            return ToolOutcome::failure("web_search", "INVALID_ARGUMENTS", "missing queries");
        };
        let queries: Vec<String> = queries
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|query| !query.is_empty())
            .map(str::to_owned)
            .collect();
        if queries.is_empty() || queries.len() > 10 {
            return ToolOutcome::failure(
                "web_search",
                "INVALID_ARGUMENTS",
                "queries must contain 1–10 non-empty strings",
            );
        }
        match self.backend.search(queries).await {
            Ok(value) => {
                let content =
                    ToolOutcome::success(serde_json::to_string_pretty(&value).unwrap_or_default());
                let citations = value
                    .get("results")
                    .and_then(Value::as_array)
                    .filter(|results| !results.is_empty())
                    .cloned();
                match citations {
                    Some(citations) => content.with_meta(json!({ "citations": citations })),
                    None => content,
                }
            }
            Err(message) => ToolOutcome::failure("web_search", "WEB_SEARCH_FAILED", message),
        }
    }
}

#[async_trait]
impl Tool for WebFetchTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "web_fetch",
            "Fetch the content of a specific HTTP(S) URL and return it decoded to text. When an answer item uses this page, put its `[n]` in one merged citation marker after the item's final punctuation, e.g. `- **Fact**: ... . [1]`.",
            json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "The HTTP(S) URL to fetch." }
                },
                "required": ["url"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(url) = args.get("url").and_then(Value::as_str) else {
            return ToolOutcome::failure("web_fetch", "INVALID_ARGUMENTS", "missing url");
        };
        match self.backend.fetch(url).await {
            Ok(page) => {
                let content = ToolOutcome::success(page.text);
                match page.citation {
                    Some(citation) => content.with_meta(json!({ "citations": [citation] })),
                    None => content,
                }
            }
            Err(message) => ToolOutcome::failure("web_fetch", "WEB_FETCH_FAILED", message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{StdHostFs, StdHostShell};

    fn ctx() -> ToolContext {
        let root = std::env::temp_dir();
        ToolContext {
            call_id: "c".into(),
            cwd: root.clone(),
            host: Arc::new(StdHostFs::new(&root)),
            shell: Arc::new(StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        }
    }

    struct EchoAsker;
    #[async_trait]
    impl QuestionAsker for EchoAsker {
        async fn ask(&self, questions: Value) -> Result<Value, String> {
            Ok(json!({ "answers": questions }))
        }
    }

    struct RelayedAsker;
    #[async_trait]
    impl QuestionAsker for RelayedAsker {
        async fn ask(&self, _questions: Value) -> Result<Value, String> {
            Ok(json!({ "answers": [], "unanswered": true, "relayed": true }))
        }
    }

    struct NoSchedule;
    #[async_trait]
    impl ScheduleBackend for NoSchedule {
        async fn list(
            &self,
            _: Option<bool>,
            _: Option<u64>,
            _: Option<u64>,
        ) -> Result<Value, String> {
            Ok(json!([]))
        }
        async fn view(&self, id: &str) -> Result<Value, String> {
            Ok(json!({"id": id}))
        }
        async fn create(&self, args: Value) -> Result<Value, String> {
            Ok(args)
        }
        async fn edit(&self, args: Value) -> Result<Value, String> {
            Ok(args)
        }
    }

    struct NoWeb;
    #[async_trait]
    impl WebBackend for NoWeb {
        async fn search(&self, queries: Vec<String>) -> Result<Value, String> {
            Ok(json!(queries))
        }
        async fn fetch(&self, url: &str) -> Result<FetchedPage, String> {
            Ok(FetchedPage {
                text: url.into(),
                citation: None,
            })
        }
    }

    #[tokio::test]
    async fn ask_user_round_trips_the_questions() {
        let outcome = AskUserQuestionTool::new(Arc::new(EchoAsker))
            .execute(
                &ctx(),
                json!({ "questions": [{ "id": "q", "question": "Continue?" }] }),
            )
            .await;
        assert!(outcome.content[0].as_text().unwrap().contains("Continue?"));
        assert!(!outcome.conclude_turn);
    }

    #[tokio::test]
    async fn a_relayed_worker_question_ends_the_lead_turn() {
        let outcome = AskUserQuestionTool::new(Arc::new(RelayedAsker))
            .execute(
                &ctx(),
                json!({ "questions": [{ "id": "q", "question": "Which file?" }] }),
            )
            .await;
        assert!(!outcome.is_error);
        assert!(outcome.conclude_turn);
    }

    #[tokio::test]
    async fn schedule_requires_the_contract_fields() {
        let tool = ScheduleCreateTool::new(Arc::new(NoSchedule));
        let outcome = tool.execute(&ctx(), json!({ "title": "t" })).await;
        assert_eq!(outcome.error.unwrap().code, "INVALID_ARGUMENTS");
    }

    #[test]
    fn schedule_success_meta_only_carries_real_records() {
        let created = schedule_meta("schedule_create", &json!({ "id": "s1", "title": "t" }));
        assert_eq!(created.unwrap()["schedule"]["id"], "s1");
        assert!(schedule_meta("schedule_edit", &json!({ "deleted": true })).is_none());
        let listed = schedule_meta("schedule_list", &json!({ "tasks": [{ "id": "s1" }] }));
        assert_eq!(listed.unwrap()["schedules"][0]["id"], "s1");
    }

    #[tokio::test]
    async fn web_search_accepts_one_to_ten_queries() {
        let tool = WebSearchTool::new(Arc::new(NoWeb));
        let outcome = tool.execute(&ctx(), json!({ "queries": ["a", "b"] })).await;
        assert!(outcome.content[0].as_text().unwrap().contains("\"a\""));
        let outcome = tool.execute(&ctx(), json!({ "queries": [] })).await;
        assert_eq!(outcome.error.unwrap().code, "INVALID_ARGUMENTS");
    }

    struct CitedWeb;
    #[async_trait]
    impl WebBackend for CitedWeb {
        async fn search(&self, _queries: Vec<String>) -> Result<Value, String> {
            Ok(json!({
                "summary": "[1] A\nhttps://a.test",
                "results": [{
                    "index": 1,
                    "kind": "web",
                    "title": "A",
                    "url": "https://a.test",
                    "snippet": "s",
                    "published": "",
                    "host": "a.test"
                }]
            }))
        }
        async fn fetch(&self, _url: &str) -> Result<FetchedPage, String> {
            Ok(FetchedPage {
                text: "page".into(),
                citation: Some(json!({
                    "index": 2,
                    "kind": "web",
                    "title": "B",
                    "url": "https://b.test",
                    "host": "b.test"
                })),
            })
        }
    }

    #[tokio::test]
    async fn web_tools_forward_citations_as_meta() {
        let web = Arc::new(CitedWeb);
        let search = WebSearchTool::new(web.clone());
        let description = search.schema().description;
        assert!(description.contains("one merged citation marker after its final punctuation"));
        assert!(description.contains("Cite only items that use the source"));
        assert!(description.contains("`- **Fact**: ... . [1,3]`"));
        assert!(!description.contains("each paragraph"));
        let outcome = search.execute(&ctx(), json!({ "queries": ["a"] })).await;
        assert_eq!(outcome.meta.as_ref().unwrap()["citations"][0]["index"], 1);
        assert_eq!(
            outcome.meta.as_ref().unwrap()["citations"][0]["host"],
            "a.test"
        );

        let fetch = WebFetchTool::new(web);
        let description = fetch.schema().description;
        assert!(
            description.contains("one merged citation marker after the item's final punctuation")
        );
        assert!(description.contains("`- **Fact**: ... . [1]`"));
        assert!(!description.contains("end of the paragraph"));
        let outcome = fetch
            .execute(&ctx(), json!({ "url": "https://b.test" }))
            .await;
        assert_eq!(outcome.meta.as_ref().unwrap()["citations"][0]["index"], 2);
    }
}
