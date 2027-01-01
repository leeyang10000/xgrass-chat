//! Host Schedule bridge for the built-in Schedules app.
//!
//! The HTTP API reads and writes the shared [`ScheduleStore`]. Fire/run-now
//! and composer prefill go through a narrow runtime hook implemented by
//! `ChatService` so the iframe never gets a chat token. The host MCP provider
//! is focus-only: it can never read or write schedule text.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use tokio::sync::broadcast;
use xgrass_app::{codes, AppError, AppKey, AppScheduleHost, LibraryHostRequest};
use xgrass_harness::llm::ToolSchema;
use xgrass_harness::tool::{DynamicTools, Tool, ToolContext, ToolOutcome};

use crate::events::ChatEvent;
use crate::schedule::{ScheduleRecord, ScheduleStore, ONLY_TARGET};

const MAX_ASK_BYTES: usize = 64 * 1024;

/// Narrow callbacks the host HTTP API needs from `ChatService`.
pub trait ScheduleRuntime: Send + Sync {
    /// Deliver the reminder (same payload as the ticker) and advance `next_at`.
    fn fire_schedule(
        &self,
        record: &ScheduleRecord,
        now: DateTime<Utc>,
        source: &str,
    ) -> Result<(), String>;
    /// Prefill the lead composer with `text`. Must not send a user turn.
    fn ask_lead(&self, text: &str) -> Result<(), String>;
}

/// Shared host bridge implementing [`AppScheduleHost`].
pub(crate) struct ScheduleHost {
    schedules: ScheduleStore,
    events: crate::events::ChatEventBus,
    invalidate_tx: broadcast::Sender<()>,
    listener: Mutex<Option<tokio::task::JoinHandle<()>>>,
    runtime: RwLock<Option<Arc<dyn ScheduleRuntime>>>,
}

impl std::fmt::Debug for ScheduleHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScheduleHost").finish_non_exhaustive()
    }
}

impl Drop for ScheduleHost {
    fn drop(&mut self) {
        if let Ok(mut listener) = self.listener.lock() {
            if let Some(handle) = listener.take() {
                handle.abort();
            }
        }
    }
}

impl ScheduleHost {
    pub(crate) fn new(
        schedules: ScheduleStore,
        events: impl Into<crate::events::ChatEventBus>,
    ) -> Self {
        let events = events.into();
        let (invalidate_tx, _) = broadcast::channel(64);
        let mut receiver = events.subscribe();
        let sender = invalidate_tx.clone();
        let listener = tokio::runtime::Handle::try_current().ok().map(|handle| {
            handle.spawn(async move {
                let mut pending_deadline: Option<tokio::time::Instant> = None;
                loop {
                    if let Some(deadline) = pending_deadline {
                        tokio::select! {
                            event = receiver.recv() => {
                                match event {
                                    Ok(event) if event_invalidates_schedule(&event) => {
                                        let _ = &deadline;
                                    }
                                    Ok(_) => {}
                                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                                    Err(broadcast::error::RecvError::Closed) => break,
                                }
                            }
                            _ = tokio::time::sleep_until(deadline) => {
                                let _ = sender.send(());
                                pending_deadline = None;
                            }
                        }
                    } else {
                        match receiver.recv().await {
                            Ok(event) if event_invalidates_schedule(&event) => {
                                pending_deadline =
                                    Some(tokio::time::Instant::now() + Duration::from_millis(80));
                            }
                            Ok(_) => {}
                            Err(broadcast::error::RecvError::Lagged(_)) => {}
                            Err(broadcast::error::RecvError::Closed) => break,
                        }
                    }
                }
            })
        });
        Self {
            schedules,
            events,
            invalidate_tx,
            listener: Mutex::new(listener),
            runtime: RwLock::new(None),
        }
    }

    pub(crate) fn set_runtime(&self, runtime: Arc<dyn ScheduleRuntime>) {
        *self.runtime.write().expect("schedule runtime lock") = Some(runtime);
    }

    pub(crate) fn schedule_exists(&self, id: &str) -> bool {
        self.schedules.get(id).is_some()
    }

    fn runtime(&self) -> Result<Arc<dyn ScheduleRuntime>, AppError> {
        self.runtime
            .read()
            .expect("schedule runtime lock")
            .clone()
            .ok_or_else(|| {
                AppError::new(
                    codes::SERVICE_FAILED,
                    "schedule runtime is not attached yet",
                )
            })
    }

    fn emit_changed(&self, schedule: Value) {
        let _ = self.events.send(ChatEvent::ScheduleChanged { schedule });
    }

    fn emit_created(&self, record: &ScheduleRecord) {
        let _ = self.events.send(ChatEvent::ScheduleCreated {
            schedule: serde_json::to_value(record).unwrap_or(Value::Null),
        });
    }

    async fn dispatch(
        &self,
        _app_key: &str,
        request: LibraryHostRequest,
    ) -> Result<Value, AppError> {
        let raw_path = request.path.as_str();
        let (method, rest) = match raw_path.split_once(' ') {
            Some((method, rest)) => (method.trim(), rest.trim()),
            None => ("GET", raw_path.trim()),
        };
        let rest = rest.trim_start_matches('/');
        let segments: Vec<&str> = rest
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect();
        match (method, segments.as_slice()) {
            ("GET" | "HEAD", []) => self.list(),
            ("POST", []) => self.create(request.body),
            ("POST", ["clear-ended"]) => self.clear_ended(),
            ("POST", ["ask"]) => self.ask(request.body),
            ("PATCH", [id]) => self.patch(id, request.body),
            ("DELETE", [id]) => self.delete(id),
            ("POST", [id, "run"]) => self.run_now(id),
            ("GET" | "HEAD", [id, "deliveries"]) => {
                self.deliveries(id, query_value(&request.query, "limit"))
            }
            _ => Err(AppError::new(codes::NOT_FOUND, "schedule route not found")),
        }
    }

    fn list(&self) -> Result<Value, AppError> {
        let mut records = self.schedules.list();
        records.sort_by_key(|record| (record.next_at.is_none(), record.next_at));
        let total = records.len();
        let schedules: Vec<Value> = records
            .into_iter()
            .map(|record| serde_json::to_value(record).unwrap_or(Value::Null))
            .collect();
        Ok(json!({ "schedules": schedules, "total": total }))
    }

    fn create(&self, body: Value) -> Result<Value, AppError> {
        let object = body.as_object().ok_or_else(|| {
            AppError::new(codes::INVALID_ARGUMENTS, "request body must be an object")
        })?;
        if let Some(unknown) = object
            .keys()
            .find(|key| !matches!(key.as_str(), "title" | "prompt" | "rrule"))
        {
            return Err(AppError::new(
                codes::INVALID_ARGUMENTS,
                format!("unknown field {unknown:?}"),
            ));
        }
        let title = validate_title(object.get("title"))?;
        let prompt = validate_prompt(object.get("prompt"))?;
        let rrule = object
            .get("rrule")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::new(codes::INVALID_ARGUMENTS, "rrule is required"))?;
        crate::rrule::parse(rrule).map_err(|error| AppError::new("invalid_rule", error))?;
        let record = self
            .schedules
            .create(&title, prompt, rrule, ONLY_TARGET, Utc::now())
            .map_err(|error| AppError::new("invalid_rule", error))?;
        self.emit_created(&record);
        Ok(serde_json::to_value(record).unwrap_or(Value::Null))
    }

    fn patch(&self, id: &str, body: Value) -> Result<Value, AppError> {
        let object = body.as_object().ok_or_else(|| {
            AppError::new(codes::INVALID_ARGUMENTS, "request body must be an object")
        })?;
        if let Some(unknown) = object
            .keys()
            .find(|key| !matches!(key.as_str(), "title" | "prompt" | "rrule" | "paused"))
        {
            return Err(AppError::new(
                codes::INVALID_ARGUMENTS,
                format!("unknown field {unknown:?}"),
            ));
        }
        let current = self
            .schedules
            .get(id)
            .ok_or_else(|| AppError::new(codes::NOT_FOUND, format!("schedule not found: {id}")))?;
        let title = match object.get("title") {
            None => None,
            Some(value) => Some(validate_title(Some(value))?),
        };
        let prompt = match object.get("prompt") {
            None => None,
            Some(value) => Some(validate_prompt(Some(value))?),
        };
        let rrule = object.get("rrule").and_then(Value::as_str);
        if let Some(value) = object.get("rrule") {
            if !value.is_string() {
                return Err(AppError::new(
                    codes::INVALID_ARGUMENTS,
                    "rrule must be a string",
                ));
            }
            crate::rrule::parse(value.as_str().unwrap_or(""))
                .map_err(|error| AppError::new("invalid_rule", error))?;
        }
        let paused = match object.get("paused") {
            None => None,
            Some(Value::Bool(value)) => Some(*value),
            Some(_) => {
                return Err(AppError::new(
                    codes::INVALID_ARGUMENTS,
                    "paused must be a boolean",
                ))
            }
        };
        let has_text_edit = title.is_some() || prompt.is_some() || rrule.is_some();
        let now = Utc::now();
        let mut record = if has_text_edit {
            self.schedules
                .edit(id, title.as_deref(), prompt, rrule, None, now)
                .map_err(|error| schedule_store_error(error))?
        } else {
            current
        };
        if let Some(paused) = paused {
            if paused {
                record = self.schedules.pause(id).map_err(schedule_store_error)?;
            } else {
                record = self
                    .schedules
                    .resume(id, now)
                    .map_err(schedule_store_error)?;
            }
        }
        self.emit_changed(serde_json::to_value(&record).unwrap_or(Value::Null));
        Ok(serde_json::to_value(&record).unwrap_or(Value::Null))
    }

    fn delete(&self, id: &str) -> Result<Value, AppError> {
        if self.schedules.get(id).is_none() {
            return Err(AppError::new(
                codes::NOT_FOUND,
                format!("schedule not found: {id}"),
            ));
        }
        let removed = self
            .schedules
            .delete(id)
            .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
        if !removed {
            return Err(AppError::new(
                codes::NOT_FOUND,
                format!("schedule not found: {id}"),
            ));
        }
        self.emit_changed(json!({ "id": id, "deleted": true }));
        Ok(json!({ "deleted": true }))
    }

    fn clear_ended(&self) -> Result<Value, AppError> {
        let deleted = self
            .schedules
            .clear_ended()
            .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
        self.emit_changed(json!({ "cleared": deleted }));
        Ok(json!({ "deleted": deleted }))
    }

    fn run_now(&self, id: &str) -> Result<Value, AppError> {
        let record = self
            .schedules
            .get(id)
            .ok_or_else(|| AppError::new(codes::NOT_FOUND, format!("schedule not found: {id}")))?;
        let runtime = self.runtime()?;
        let now = Utc::now();
        runtime
            .fire_schedule(&record, now, "run_now")
            .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
        let updated = self.schedules.get(id).unwrap_or(record);
        self.emit_changed(serde_json::to_value(&updated).unwrap_or(Value::Null));
        Ok(json!({
            "queued": true,
            "schedule": serde_json::to_value(&updated).unwrap_or(Value::Null),
        }))
    }

    fn deliveries(&self, id: &str, limit_raw: Option<&str>) -> Result<Value, AppError> {
        if self.schedules.get(id).is_none() {
            return Err(AppError::new(
                codes::NOT_FOUND,
                format!("schedule not found: {id}"),
            ));
        }
        let limit = match limit_raw.map(str::trim).filter(|value| !value.is_empty()) {
            None => 50usize,
            Some(raw) => raw
                .parse::<usize>()
                .map_err(|_| AppError::new(codes::INVALID_ARGUMENTS, "limit must be an integer"))?
                .clamp(1, 100),
        };
        let deliveries = self
            .schedules
            .list_deliveries(id, limit)
            .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
        let rows: Vec<Value> = deliveries
            .into_iter()
            .map(|delivery| {
                json!({
                    "id": delivery.id,
                    "occurredAt": delivery.occurred_at,
                    "source": delivery.source,
                })
            })
            .collect();
        Ok(json!({ "deliveries": rows }))
    }

    fn ask(&self, body: Value) -> Result<Value, AppError> {
        let object = body.as_object().ok_or_else(|| {
            AppError::new(codes::INVALID_ARGUMENTS, "request body must be an object")
        })?;
        if let Some(unknown) = object.keys().find(|key| key.as_str() != "text") {
            return Err(AppError::new(
                codes::INVALID_ARGUMENTS,
                format!("unknown field {unknown:?}"),
            ));
        }
        let text = object
            .get("text")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| AppError::new(codes::INVALID_ARGUMENTS, "text is required"))?;
        if text.len() > MAX_ASK_BYTES {
            return Err(AppError::new(
                codes::PAYLOAD_TOO_LARGE,
                format!("text exceeds {MAX_ASK_BYTES} bytes"),
            ));
        }
        let runtime = self.runtime()?;
        runtime
            .ask_lead(text)
            .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
        Ok(json!({ "ok": true }))
    }
}

impl AppScheduleHost for ScheduleHost {
    fn handle<'a>(
        &'a self,
        app_key: &'a str,
        request: LibraryHostRequest,
    ) -> Pin<Box<dyn Future<Output = Result<Value, AppError>> + Send + 'a>> {
        Box::pin(self.dispatch(app_key, request))
    }

    fn subscribe_changes(&self, _app_key: &str) -> Result<broadcast::Receiver<()>, AppError> {
        Ok(self.invalidate_tx.subscribe())
    }
}

fn event_invalidates_schedule(event: &ChatEvent) -> bool {
    matches!(
        event,
        ChatEvent::ScheduleCreated { .. }
            | ChatEvent::ScheduleChanged { .. }
            | ChatEvent::ScheduleTrigger { .. }
    )
}

fn query_value<'a>(query: &'a [(String, String)], key: &str) -> Option<&'a str> {
    query
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

fn validate_title(value: Option<&Value>) -> Result<String, AppError> {
    let title = value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::new(codes::INVALID_ARGUMENTS, "title is required"))?;
    if title.chars().count() > 120 {
        return Err(AppError::new(
            codes::INVALID_ARGUMENTS,
            "title must be 1-120 characters",
        ));
    }
    Ok(title.to_string())
}

fn validate_prompt(value: Option<&Value>) -> Result<&str, AppError> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::new(codes::INVALID_ARGUMENTS, "prompt is required"))
}

fn schedule_store_error(error: String) -> AppError {
    if error.starts_with("not_future") {
        AppError::new("not_future", error)
    } else if error.starts_with("schedule not found") {
        AppError::new(codes::NOT_FOUND, error)
    } else {
        AppError::new("invalid_rule", error)
    }
}

// ---------------------------------------------------------------------------
// Schedule host MCP provider: only `focus`

pub(crate) struct ScheduleMcpProvider {
    pub(crate) manager: Arc<xgrass_app::AppManager>,
    pub(crate) app_key: AppKey,
    pub(crate) server: String,
    pub(crate) schedule_host: Arc<ScheduleHost>,
    pub(crate) events: crate::events::ChatEventBus,
}

impl ScheduleMcpProvider {
    pub(crate) fn tool_names(&self) -> Vec<String> {
        vec![format!("mcp__{}__focus", self.server)]
    }
}

impl DynamicTools for ScheduleMcpProvider {
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        vec![Arc::new(ScheduleFocusTool {
            manager: self.manager.clone(),
            app_key: self.app_key.clone(),
            server: self.server.clone(),
            schedule_host: self.schedule_host.clone(),
            events: self.events.clone(),
        })]
    }
}

struct ScheduleFocusTool {
    manager: Arc<xgrass_app::AppManager>,
    app_key: AppKey,
    server: String,
    schedule_host: Arc<ScheduleHost>,
    events: crate::events::ChatEventBus,
}

#[async_trait]
impl Tool for ScheduleFocusTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            format!("mcp__{}__focus", self.server),
            "Show the built-in Schedules panel and optionally focus one schedule by string id. Display only: it never returns schedule titles, instructions, rules or access tokens.",
            json!({
                "type": "object",
                "properties": {
                    "scheduleId": {
                        "type": "string",
                        "description": "Schedule id to focus; omit to just bring the Schedules panel forward."
                    }
                },
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let name = format!("mcp__{}__focus", self.server);
        let Some(object) = args.as_object() else {
            return ToolOutcome::failure(&name, "INVALID_ARGUMENTS", "arguments must be an object");
        };
        if let Some(unknown) = object.keys().find(|key| key.as_str() != "scheduleId") {
            return ToolOutcome::failure(
                &name,
                "INVALID_ARGUMENTS",
                format!("unknown argument {unknown:?}"),
            );
        }
        let schedule_id = match object.get("scheduleId") {
            None => None,
            Some(Value::String(id)) if !id.trim().is_empty() => Some(id.clone()),
            Some(_) => {
                return ToolOutcome::failure(
                    &name,
                    "INVALID_ARGUMENTS",
                    "scheduleId must be a non-empty string",
                )
            }
        };
        if let Some(id) = schedule_id.as_deref() {
            if !self.schedule_host.schedule_exists(id) {
                return ToolOutcome::failure(
                    &name,
                    "NOT_FOUND",
                    format!("schedule {id} does not exist"),
                );
            }
        }
        if let Err(error) = crate::apps::show_running_app_record(
            &self.manager,
            &self.events,
            &self.app_key,
            Some("worker"),
        ) {
            return ToolOutcome::failure(&name, error.code, error.message);
        }
        if let Some(id) = schedule_id {
            match self.manager.publish_focus(&self.app_key, "schedule", &id) {
                Ok(seq) => ToolOutcome::success(format!(
                    "Schedules focus requested (seq {seq}) for schedule {id}"
                )),
                Err(error) => ToolOutcome::failure(&name, error.code, error.message),
            }
        } else {
            ToolOutcome::success("Schedules focus requested".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::events::ChatEvent;
    use std::path::{Path, PathBuf};
    use std::time::Duration;
    use xgrass_harness::llm::ContentBlock;

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "xgrass-schedule-host-{label}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn write_schedule_app(builtin: &Path) {
        let app = builtin.join("schedule").join("app");
        std::fs::create_dir_all(app.join("ui")).unwrap();
        std::fs::write(
            app.join("app.json"),
            serde_json::to_string_pretty(&json!({
                "id": "schedule",
                "name": "Schedules",
                "version": "0.1.0",
                "channel": "release",
                "category": "system",
                "multiInstance": false,
                "ui": { "type": "static", "entry": "ui/index.html" },
                "host": { "schedule": true },
                "mcp": [{ "name": "schedule", "command": "host", "args": [] }]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(app.join("ui/index.html"), "<h1>schedules</h1>").unwrap();
    }

    #[tokio::test]
    async fn schedule_focus_mcp_validates_arguments_opens_worker_ui_and_publishes_final_intent() {
        let root = temp_root("mcp");
        let workdir = root.join("work");
        std::fs::create_dir_all(&workdir).unwrap();
        let builtin = root.join("builtin");
        write_schedule_app(&builtin);
        let manager = xgrass_app::AppManager::start_with_gateway(
            xgrass_app::AppConfig::new(root.join("home/apps"), workdir.clone())
                .with_builtin_apps(&builtin),
        )
        .await
        .unwrap();
        let db = Db::open(&root.join("data/xgrass.db")).unwrap();
        let store = ScheduleStore::load(&db).unwrap();
        let record = store
            .create(
                "secret schedule title",
                "secret prompt",
                "DTSTART:20990101T090000Z\nRRULE:FREQ=DAILY",
                "this_session",
                Utc::now(),
            )
            .unwrap();
        let (chat_events, _) = crate::events::ChatEventBus::channel(64);
        let host = Arc::new(ScheduleHost::new(store, chat_events.clone()));
        manager.attach_schedule(host.clone());
        let key = AppKey::release("schedule");
        manager.start(&key).await.unwrap();
        let provider = ScheduleMcpProvider {
            manager: manager.clone(),
            app_key: key.clone(),
            server: "app-schedule-schedule".into(),
            schedule_host: host,
            events: chat_events.clone(),
        };
        let mut chat_rx = chat_events.subscribe();
        assert_eq!(
            provider.tool_names(),
            vec!["mcp__app-schedule-schedule__focus".to_string()]
        );
        let tools = provider.tools();
        assert_eq!(tools.len(), 1);
        let tool = tools[0].clone();
        let schema = tool.schema();
        assert_eq!(schema.name, "mcp__app-schedule-schedule__focus");
        assert_eq!(
            schema.parameters["properties"]["scheduleId"]["type"],
            "string"
        );
        assert_eq!(schema.parameters["additionalProperties"], false);
        assert!(!schema.description.contains("write"));
        let ctx = ToolContext {
            call_id: "call-1".into(),
            cwd: workdir.clone(),
            host: Arc::new(xgrass_harness::host::StdHostFs::new(&workdir)),
            shell: Arc::new(xgrass_harness::host::StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        };
        for bad in [
            json!([]),
            json!({ "scheduleId": 1 }),
            json!({ "scheduleId": "" }),
            json!({ "scheduleId": null }),
            json!({ "scheduleId": record.id.clone(), "extra": true }),
        ] {
            let outcome = tool.execute(&ctx, bad.clone()).await;
            assert!(outcome.is_error, "{bad}");
            assert_eq!(
                outcome.error.expect("error").code,
                "INVALID_ARGUMENTS",
                "{bad}"
            );
            assert!(
                tokio::time::timeout(Duration::from_millis(30), chat_rx.recv())
                    .await
                    .is_err()
            );
            assert!(manager
                .wait_focus(&key, 0, Duration::from_millis(20))
                .await
                .is_none());
        }
        let missing = tool
            .execute(&ctx, json!({ "scheduleId": "missing-id" }))
            .await;
        assert!(missing.is_error);
        assert_eq!(missing.error.expect("error").code, "NOT_FOUND");

        let no_id = tool.execute(&ctx, json!({})).await;
        assert!(!no_id.is_error);
        let event = tokio::time::timeout(Duration::from_millis(500), chat_rx.recv())
            .await
            .unwrap()
            .unwrap();
        let ChatEvent::AppOpen { app, source } = event else {
            panic!("expected worker app-open");
        };
        assert_eq!(source.as_deref(), Some("worker"));
        assert_eq!(app["app"]["key"], "release:schedule");
        let intent = manager
            .wait_focus(&key, 0, Duration::from_millis(200))
            .await
            .expect("app focus intent");
        assert_eq!(intent.kind, "app");
        assert_eq!(intent.id, "release:schedule");
        let seq_after_app = intent.seq;

        let focused = tool.execute(&ctx, json!({ "scheduleId": record.id })).await;
        assert!(!focused.is_error);
        let event = tokio::time::timeout(Duration::from_millis(500), chat_rx.recv())
            .await
            .unwrap()
            .unwrap();
        let ChatEvent::AppOpen { .. } = event else {
            panic!("expected worker app-open");
        };
        let intent = manager
            .wait_focus(&key, seq_after_app, Duration::from_millis(200))
            .await
            .expect("schedule focus intent");
        assert_eq!(intent.kind, "schedule");
        assert_eq!(intent.id, record.id);
        assert_eq!(intent.seq, seq_after_app + 2);
        let text = focused
            .content
            .iter()
            .filter_map(ContentBlock::as_text)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!text.contains("secret schedule title"), "{text}");
        assert!(!text.contains("secret prompt"), "{text}");
        assert!(!text.contains("http://"), "{text}");
        assert!(!text.contains("scheduleAccess"), "{text}");

        manager.stop(&key).await.unwrap();
        let stopped = tool.execute(&ctx, json!({})).await;
        assert!(stopped.is_error);
        assert_eq!(stopped.error.expect("error").code, "app_stopped");
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn schedule_host_api_lists_validates_and_manages_schedules() {
        let root = temp_root("api");
        let db = Db::open(&root.join("xgrass.db")).unwrap();
        let store = ScheduleStore::load(&db).unwrap();
        let (events, _) = crate::events::ChatEventBus::channel(64);
        let host = ScheduleHost::new(store.clone(), events);
        let request = |path: &str, body: Value| LibraryHostRequest {
            path: path.to_string(),
            query: Vec::new(),
            body,
        };
        let created = host
            .handle(
                "release:schedule",
                request(
                    "POST ",
                    json!({
                        "title": "  Daily standup  ",
                        "prompt": "Summarize",
                        "rrule": "DTSTART:20990101T090000Z\nRRULE:FREQ=DAILY"
                    }),
                ),
            )
            .await
            .unwrap();
        assert_eq!(created["title"], "Daily standup");
        assert_eq!(created["target"], "this_session");
        assert_eq!(created["paused"], false);
        let id = created["id"].as_str().unwrap().to_string();
        let list = host
            .handle("release:schedule", request("GET ", Value::Null))
            .await
            .unwrap();
        assert_eq!(list["total"], 1);
        assert_eq!(list["schedules"][0]["id"], id);

        let invalid = host
            .handle(
                "release:schedule",
                request(
                    "POST ",
                    json!({ "title": "x", "prompt": "p", "rrule": "bad" }),
                ),
            )
            .await
            .unwrap_err();
        assert_eq!(invalid.code, "invalid_rule");
        let long_title = "x".repeat(121);
        let invalid_title = host
            .handle(
                "release:schedule",
                request(
                    "POST ",
                    json!({ "title": long_title, "prompt": "p", "rrule": "DTSTART:20990101T090000Z\nRRULE:FREQ=DAILY" }),
                ),
            )
            .await
            .unwrap_err();
        assert_eq!(invalid_title.code, codes::INVALID_ARGUMENTS);

        let paused = host
            .handle(
                "release:schedule",
                request(&format!("PATCH {id}"), json!({ "paused": true })),
            )
            .await
            .unwrap();
        assert_eq!(paused["paused"], true);
        assert!(paused["nextAt"].is_null());
        let resumed = host
            .handle(
                "release:schedule",
                request(&format!("PATCH {id}"), json!({ "paused": false })),
            )
            .await
            .unwrap();
        assert_eq!(resumed["paused"], false);
        assert!(resumed["nextAt"].is_number());

        let body = host
            .handle(
                "release:schedule",
                request(&format!("GET {id}/deliveries"), Value::Null),
            )
            .await
            .unwrap();
        assert_eq!(body["deliveries"], json!([]));
        store
            .append_delivery(&id, Utc::now().timestamp_millis(), "run_now")
            .unwrap();
        let body = host
            .handle(
                "release:schedule",
                request(&format!("GET {id}/deliveries"), Value::Null),
            )
            .await
            .unwrap();
        assert_eq!(body["deliveries"][0]["source"], "run_now");
        assert!(body["deliveries"][0].get("scheduleId").is_none());

        let ask = host
            .handle(
                "release:schedule",
                request("POST ask", json!({ "text": "   " })),
            )
            .await
            .unwrap_err();
        assert_eq!(ask.code, codes::INVALID_ARGUMENTS);
        let ask = host
            .handle(
                "release:schedule",
                request("POST ask", json!({ "text": "create a reminder" })),
            )
            .await
            .unwrap_err();
        assert_eq!(ask.code, codes::SERVICE_FAILED);

        let deleted = host
            .handle(
                "release:schedule",
                request(&format!("DELETE {id}"), Value::Null),
            )
            .await
            .unwrap();
        assert_eq!(deleted["deleted"], true);
        let not_found = host
            .handle(
                "release:schedule",
                request(&format!("PATCH {id}"), json!({ "paused": true })),
            )
            .await
            .unwrap_err();
        assert_eq!(not_found.code, codes::NOT_FOUND);
        let _ = std::fs::remove_dir_all(root);
    }
}
