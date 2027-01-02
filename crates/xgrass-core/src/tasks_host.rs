//! Host Tasks bridge for the built-in read-only Tasks app.
//!
//! The snapshot is a strict projection of the orchestration tables
//! (`tasks`, referenced `classes` and `sub_agents`) plus each task's most
//! recent non-empty `todo_write` checklist read from its child session log.
//! Nothing here mutates tasks or exposes prompts, routes, history or tokens.
//! Child history extraction is cached per session and verified against the
//! session log path plus file length/mtime so unchanged refreshes do not
//! re-parse JSONL/zstd logs. Historical artifact backfill scans main-session
//! logs on a dedicated thread so the first `/board` paint is not blocked by
//! a large chat history.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::broadcast;
use xgrass_app::{codes, AppError, AppKey, AppTasksHost};
use xgrass_harness::llm::{ContentBlock, Message, ToolSchema};
use xgrass_harness::session::{log_path, read_session_events, SessionEvent, SessionStoreConfig};
use xgrass_harness::tool::{DynamicTools, Tool, ToolContext, ToolOutcome};

use crate::agent_class::{ClassStore, TaskFilter};
use crate::events::ChatEvent;

#[derive(Clone, Debug, PartialEq, Eq)]
struct TasksConfig {
    data_dir: PathBuf,
    workdir: PathBuf,
}

#[derive(Clone, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
}

#[derive(Clone, Default)]
struct SessionDisplay {
    todos: Vec<Value>,
    todos_state: String,
    title: String,
    summary: String,
    error: String,
}

struct CacheEntry {
    path: PathBuf,
    stamp: Option<FileStamp>,
    display: SessionDisplay,
}

struct TodoCache {
    entries: HashMap<String, CacheEntry>,
    locks: HashMap<String, Arc<Mutex<()>>>,
}

impl TodoCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            locks: HashMap::new(),
        }
    }
}

/// Shared host bridge implementing [`AppTasksHost`]. Core attaches one
/// instance to the app manager and reuses it across runtime rebuilds.
pub(crate) struct TasksHost {
    classes: ClassStore,
    config: RwLock<TasksConfig>,
    cache: Arc<Mutex<TodoCache>>,
    invalidate_tx: broadcast::Sender<()>,
    listener: Mutex<Option<tokio::task::JoinHandle<()>>>,
    parse_count: Arc<AtomicUsize>,
    artifacts: RwLock<Option<Arc<crate::artifacts::ArtifactStore>>>,
    backfill_started: AtomicBool,
    warm_started: AtomicBool,
}

impl std::fmt::Debug for TasksHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TasksHost").finish_non_exhaustive()
    }
}

impl Drop for TasksHost {
    fn drop(&mut self) {
        if let Ok(mut listener) = self.listener.lock() {
            if let Some(handle) = listener.take() {
                handle.abort();
            }
        }
    }
}

impl TasksHost {
    pub(crate) fn new(
        classes: ClassStore,
        data_dir: PathBuf,
        workdir: PathBuf,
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
                                    Ok(event) if event_invalidates_tasks(&event) => {
                                        // Keep the original deadline so a burst
                                        // coalesces into one signal and cannot
                                        // postpone it indefinitely.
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
                            Ok(event) if event_invalidates_tasks(&event) => {
                                pending_deadline =
                                    Some(tokio::time::Instant::now() + Duration::from_millis(120));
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
            classes,
            config: RwLock::new(TasksConfig { data_dir, workdir }),
            cache: Arc::new(Mutex::new(TodoCache::new())),
            invalidate_tx,
            listener: Mutex::new(listener),
            parse_count: Arc::new(AtomicUsize::new(0)),
            artifacts: RwLock::new(None),
            backfill_started: AtomicBool::new(false),
            warm_started: AtomicBool::new(false),
        }
    }

    /// Attach the delivered-artifact catalog so snapshots can include each
    /// task's current-workspace delivery count. Optional in unit tests.
    /// Historical session-log backfill runs off the `/board` path.
    pub(crate) fn attach_artifacts(&self, artifacts: Option<Arc<crate::artifacts::ArtifactStore>>) {
        *self.artifacts.write().expect("tasks artifacts lock") = artifacts.clone();
        if let Some(store) = artifacts {
            self.spawn_artifact_backfill(store);
        }
    }

    /// Prefetch the board into the session-display cache so the first UI
    /// `/board` is a stamp check instead of a cold JSONL parse.
    pub(crate) fn warm_board(self: &Arc<Self>) {
        if self.warm_started.swap(true, Ordering::SeqCst) {
            return;
        }
        let host = Arc::clone(self);
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            self.warm_started.store(false, Ordering::SeqCst);
            return;
        };
        handle.spawn(async move {
            let _ = host.board_snapshot().await;
        });
    }

    /// Scan main-session logs on a dedicated OS thread so the tokio blocking
    /// pool (and therefore `/board`) is never queued behind a huge history.
    fn spawn_artifact_backfill(&self, store: Arc<crate::artifacts::ArtifactStore>) {
        if self.backfill_started.swap(true, Ordering::SeqCst) {
            return;
        }
        let workdir = self
            .config
            .read()
            .expect("tasks config lock")
            .workdir
            .clone();
        let sender = self.invalidate_tx.clone();
        let started = std::thread::Builder::new()
            .name("tasks-artifact-backfill".into())
            .spawn(move || {
                store.backfill_workspace(&workdir);
                let _ = sender.send(());
            });
        if started.is_err() {
            self.backfill_started.store(false, Ordering::SeqCst);
        }
    }

    /// Configuration rebuild: update the session root/workdir and drop cached
    /// checklists when either path changes. The event listener is reused, so a
    /// rebuild never doubles subscriptions.
    pub(crate) fn update_config(&self, data_dir: &Path, workdir: &Path) {
        let mut changed = false;
        {
            let mut config = self.config.write().expect("tasks config lock");
            if config.data_dir != data_dir || config.workdir != workdir {
                config.data_dir = data_dir.to_path_buf();
                config.workdir = workdir.to_path_buf();
                changed = true;
            }
        }
        if changed {
            let mut cache = self.cache.lock().expect("tasks cache lock");
            cache.entries.clear();
            self.backfill_started.store(false, Ordering::SeqCst);
            self.warm_started.store(false, Ordering::SeqCst);
            if let Some(store) = self.artifacts.read().expect("tasks artifacts lock").clone() {
                self.spawn_artifact_backfill(store);
            }
        }
    }

    pub(crate) fn task_exists(&self, task_id: i64) -> Result<bool, AppError> {
        // Drafts are not on the board, so they cannot be focused there.
        self.classes
            .task_exists(task_id)
            .and_then(|exists| {
                if exists {
                    Ok(!self.classes.get_task(task_id)?.is_draft())
                } else {
                    Ok(false)
                }
            })
            .map_err(|error| {
                AppError::new(
                    codes::SERVICE_FAILED,
                    format!("read task {task_id}: {error}"),
                )
            })
    }

    pub(crate) async fn board_snapshot(&self) -> Result<Value, AppError> {
        let config = self.config.read().expect("tasks config lock").clone();
        let classes = self.classes.clone();
        let cache = self.cache.clone();
        let parse_count = self.parse_count.clone();
        let artifacts = self.artifacts.read().expect("tasks artifacts lock").clone();
        tokio::task::spawn_blocking(move || {
            build_board(
                &classes,
                &config,
                &cache,
                &parse_count,
                artifacts.as_deref(),
            )
        })
        .await
        .map_err(|error| {
            AppError::new(
                codes::SERVICE_FAILED,
                format!("tasks snapshot task failed: {error}"),
            )
        })?
    }

    #[cfg(test)]
    pub(crate) fn parse_count(&self) -> usize {
        self.parse_count.load(Ordering::SeqCst)
    }
}

impl AppTasksHost for TasksHost {
    fn board<'a>(
        &'a self,
        _app_key: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Value, AppError>> + Send + 'a>> {
        Box::pin(self.board_snapshot())
    }

    fn subscribe_changes(&self, _app_key: &str) -> Result<broadcast::Receiver<()>, AppError> {
        Ok(self.invalidate_tx.subscribe())
    }
}

fn event_invalidates_tasks(event: &ChatEvent) -> bool {
    match event {
        ChatEvent::Subagent { agent } => match agent.get("event").and_then(Value::as_str) {
            None | Some("") => true,
            Some(
                "waiting-user"
                | "question-answered"
                | "question-unanswered"
                | "interrupted"
                | "retry"
                | "message",
            ) => true,
            Some("tool-end") => {
                let tool = agent.get("tool").and_then(Value::as_str).unwrap_or("");
                tool == "todo_write"
                    || agent
                        .get("details")
                        .and_then(|details| details.get("todos"))
                        .is_some_and(Value::is_array)
            }
            Some(_) => false,
        },
        ChatEvent::SubagentSettled { .. }
        | ChatEvent::SubagentSummary { .. }
        | ChatEvent::SubagentReport { .. } => true,
        ChatEvent::ToolEnd { tool_name, .. } => matches!(
            tool_name.as_str(),
            "dispatch_task" | "send_subagent" | "sub_agent" | "agent_class"
        ),
        _ => false,
    }
}

fn build_board(
    classes: &ClassStore,
    config: &TasksConfig,
    cache: &Arc<Mutex<TodoCache>>,
    parse_count: &Arc<AtomicUsize>,
    artifacts: Option<&crate::artifacts::ArtifactStore>,
) -> Result<Value, AppError> {
    let mut tasks = classes
        .list_tasks(TaskFilter::default())
        .map_err(|error| AppError::new(codes::SERVICE_FAILED, format!("read tasks: {error}")))?;
    // A blank draft has no work to show; it joins the board once started.
    tasks.retain(|task| !task.is_draft());
    let all_classes = classes
        .list_classes()
        .map_err(|error| AppError::new(codes::SERVICE_FAILED, format!("read classes: {error}")))?;
    let all_sub_agents = classes.list_sub_agents().map_err(|error| {
        AppError::new(codes::SERVICE_FAILED, format!("read sub-agents: {error}"))
    })?;
    let class_by_id: HashMap<i64, _> = all_classes
        .into_iter()
        .map(|class| (class.id, class))
        .collect();
    let sub_by_id: HashMap<i64, _> = all_sub_agents
        .into_iter()
        .map(|sub| (sub.id, sub))
        .collect();

    let store = SessionStoreConfig::new(config.data_dir.join("sessions"));
    let cwd = config.workdir.to_string_lossy().into_owned();
    // Delivery counts come from the already-recorded catalog. Historical
    // session-log backfill is started from `attach_artifacts` and must not
    // sit on this path — a long main-agent JSONL would freeze first paint.
    let delivery_counts = match artifacts {
        Some(store) => store.counts_by_task(&config.workdir).unwrap_or_default(),
        None => HashMap::new(),
    };
    let displays = load_session_displays(&tasks, &store, &cwd, cache, parse_count);
    let mut referenced_classes: BTreeMap<i64, Value> = BTreeMap::new();
    let mut referenced_subs: BTreeMap<i64, Value> = BTreeMap::new();
    let mut tasks_out = Vec::with_capacity(tasks.len());

    for task in tasks {
        referenced_classes.entry(task.class_id).or_insert_with(|| {
            let name = class_by_id
                .get(&task.class_id)
                .map(|class| class.name.clone())
                .unwrap_or_else(|| format!("class {}", task.class_id));
            json!({ "id": task.class_id, "name": name })
        });
        referenced_subs.entry(task.sub_agent_id).or_insert_with(|| {
            match sub_by_id.get(&task.sub_agent_id) {
                Some(sub) => json!({
                    "id": sub.id,
                    "classId": sub.class_id,
                    "name": sub.name,
                    "status": sub.status,
                }),
                None => json!({
                    "id": task.sub_agent_id,
                    "classId": task.class_id,
                    "name": format!("sub-agent {}", task.sub_agent_id),
                    "status": "deleted",
                }),
            }
        });
        let display = displays.get(&task.id).cloned().unwrap_or_default();
        let delivery_count = delivery_counts.get(&task.id).copied().unwrap_or(0);
        let title = if !task.title.trim().is_empty() {
            task.title.clone()
        } else {
            display.title.clone()
        };
        tasks_out.push(json!({
            "id": task.id,
            "classId": task.class_id,
            "subAgentId": task.sub_agent_id,
            "task": task.task,
            "title": title,
            "summary": display.summary,
            "error": display.error,
            "deliveryCount": delivery_count,
            "status": task.status,
            "createdAt": task.created_at,
            "updatedAt": task.updated_at,
            "todos": display.todos,
            "todosState": if display.todos_state.is_empty() { "none" } else { display.todos_state.as_str() },
        }));
    }

    Ok(json!({
        "classes": referenced_classes.into_values().collect::<Vec<_>>(),
        "subAgents": referenced_subs.into_values().collect::<Vec<_>>(),
        "tasks": tasks_out,
    }))
}

/// Load each child session's display fields. Unchanged logs hit the stamp
/// cache; first-open misses parse in parallel so a board of many tasks does
/// not wait on a single sequential JSONL walk.
fn load_session_displays(
    tasks: &[crate::agent_class::TaskRecord],
    store: &SessionStoreConfig,
    cwd: &str,
    cache: &Arc<Mutex<TodoCache>>,
    parse_count: &Arc<AtomicUsize>,
) -> HashMap<i64, SessionDisplay> {
    struct WorkItem {
        task_id: i64,
        session_id: String,
    }
    let items: Vec<WorkItem> = tasks
        .iter()
        .filter_map(|task| {
            let session_id = task.session_id.as_deref()?.trim();
            if session_id.is_empty() {
                return None;
            }
            Some(WorkItem {
                task_id: task.id,
                session_id: session_id.to_string(),
            })
        })
        .collect();
    if items.is_empty() {
        return HashMap::new();
    }
    if items.len() == 1 {
        let item = &items[0];
        let mut map = HashMap::with_capacity(1);
        map.insert(
            item.task_id,
            load_session_display(
                store,
                cwd,
                cache,
                parse_count,
                &item.session_id,
                item.task_id,
            ),
        );
        return map;
    }
    let workers = items.len().min(4);
    let next = AtomicUsize::new(0);
    let results = Mutex::new(HashMap::with_capacity(items.len()));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                if index >= items.len() {
                    break;
                }
                let item = &items[index];
                let display = load_session_display(
                    store,
                    cwd,
                    cache,
                    parse_count,
                    &item.session_id,
                    item.task_id,
                );
                results
                    .lock()
                    .expect("tasks display results")
                    .insert(item.task_id, display);
            });
        }
    });
    results.into_inner().expect("tasks display results")
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(FileStamp {
        len: meta.len(),
        modified: meta.modified().ok(),
    })
}

fn load_session_display(
    store: &SessionStoreConfig,
    cwd: &str,
    cache: &Arc<Mutex<TodoCache>>,
    parse_count: &Arc<AtomicUsize>,
    session_id: &str,
    task_id: i64,
) -> SessionDisplay {
    let path = log_path(store, Some(cwd), session_id);
    let session_lock = {
        let mut guard = cache.lock().expect("tasks cache lock");
        guard
            .locks
            .entry(session_id.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    };
    let _session_guard = session_lock
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let stamp = file_stamp(&path);
    {
        let guard = cache.lock().expect("tasks cache lock");
        if let Some(entry) = guard.entries.get(session_id) {
            if entry.path == path && entry.stamp == stamp {
                return entry.display.clone();
            }
        }
    }
    // Never hold the cache lock (or a SQLite lock) across session file I/O.
    // A log that cannot be read yields an empty display; callers distinguish
    // this from an explicit clearing by keeping the real task status.
    let display = match read_session_events(store, Some(cwd), session_id) {
        Ok((_header, events)) => {
            parse_count.fetch_add(1, Ordering::SeqCst);
            let mut display = extract_session_display(&events, task_id);
            let (todos, todos_state) = extract_todos_with_state(&events, task_id);
            display.todos = todos;
            display.todos_state = todos_state.to_string();
            display
        }
        Err(_) => SessionDisplay {
            todos_state: "unavailable".into(),
            ..SessionDisplay::default()
        },
    };
    let stamp_after = file_stamp(&path);
    {
        let mut guard = cache.lock().expect("tasks cache lock");
        guard.entries.insert(
            session_id.to_string(),
            CacheEntry {
                path,
                stamp: stamp_after,
                display: display.clone(),
            },
        );
    }
    display
}

/// Extract display-safe result summary, title and failure reason from a child
/// session log. Only explicitly recorded `subagent/summary` content and
/// concrete error events are used; nothing is inferred from task text.
fn extract_session_display(events: &[SessionEvent], _task_id: i64) -> SessionDisplay {
    let mut display = SessionDisplay::default();
    if let Some(event) = events
        .iter()
        .rev()
        .find(|event| event.kind == "subagent/summary")
    {
        if let Some(title) = event.data.get("title").and_then(Value::as_str) {
            display.title = collapse_short(title, 120);
        }
        if let Some(summary) = event.data.get("summary").and_then(Value::as_str) {
            display.summary = collapse_short(summary, 240);
        }
    }
    for event in events.iter().rev() {
        let reason = match event.kind.as_str() {
            "turn/end" => {
                let reason = event.data.get("reason");
                let kind = reason
                    .and_then(|value| value.get("kind"))
                    .and_then(Value::as_str);
                if !matches!(kind, Some("error") | Some("aborted")) {
                    continue;
                }
                reason
                    .and_then(|value| {
                        value
                            .get("error")
                            .and_then(|error| error.get("message"))
                            .or_else(|| value.get("message"))
                    })
                    .and_then(Value::as_str)
            }
            "error" => event
                .data
                .get("message")
                .or_else(|| event.data.get("error"))
                .and_then(Value::as_str),
            _ => None,
        };
        if let Some(message) = reason.map(str::trim).filter(|text| !text.is_empty()) {
            display.error = collapse_short(message, 240);
            break;
        }
    }
    // Only use an error while there is no recorded completion summary.
    if !display.summary.is_empty() {
        display.error.clear();
    }
    display
}

fn collapse_short(value: &str, limit: usize) -> String {
    let mut text = value
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            line.trim_start_matches(|ch: char| matches!(ch, '#' | '>' | '-' | '*' | ' '))
                .trim()
        })
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > limit {
        text = text
            .chars()
            .take(limit.saturating_sub(1))
            .collect::<String>()
            + "…";
    }
    text
}

/// Mirror `TaskPreview.tsx::latestTodos`: walk backwards for the newest
/// executed `todo_write` tool result. `details` is `tool/result.meta.todos`,
/// with the legacy `todo/write` event immediately after a meta-less result as
/// fallback. Only the latest executed result counts: an explicit empty array
/// clears the checklist, and invalid records are reported distinctly instead
/// of resurrecting an older checklist or pretending all steps are complete.
pub(crate) fn extract_latest_todos(events: &[SessionEvent], task_id: i64) -> Vec<Value> {
    extract_todos_with_state(events, task_id).0
}

fn extract_todos_with_state(events: &[SessionEvent], task_id: i64) -> (Vec<Value>, &'static str) {
    let mut call_names: HashMap<String, String> = HashMap::new();
    for event in events {
        if event.kind != "assistant/message" {
            continue;
        }
        let Some(message) = event.data.get("message") else {
            continue;
        };
        let Ok(Message::Assistant { content, .. }) =
            serde_json::from_value::<Message>(message.clone())
        else {
            continue;
        };
        for block in content {
            if let ContentBlock::ToolCall { id, name, .. } = block {
                call_names.insert(id, name);
            }
        }
    }
    let by_seq: HashMap<u64, &SessionEvent> =
        events.iter().map(|event| (event.seq, event)).collect();
    for event in events.iter().rev() {
        if event.kind != "tool/result" {
            continue;
        }
        let Some(message) = event.data.get("message") else {
            continue;
        };
        let Ok(Message::Tool { tool_call_id, .. }) =
            serde_json::from_value::<Message>(message.clone())
        else {
            continue;
        };
        if call_names.get(&tool_call_id).map(String::as_str) != Some("todo_write") {
            continue;
        }
        let meta = event.data.get("meta");
        let mut raw = meta.and_then(|meta| meta.get("todos"));
        if meta.is_none() {
            if let Some(next) = by_seq.get(&(event.seq + 1)) {
                if next.kind == "todo/write" {
                    raw = next.data.get("todos");
                }
            }
        }
        let Some(items) = raw.and_then(Value::as_array) else {
            // A meta record without a todo array is an invalid record; keep
            // looking at earlier valid results instead of treating it as done.
            continue;
        };
        if items.is_empty() {
            return (Vec::new(), "cleared");
        }
        let mut todos = Vec::new();
        let mut invalid = 0usize;
        for (index, item) in items.iter().enumerate() {
            let Some(object) = item.as_object() else {
                invalid += 1;
                continue;
            };
            let Some(content) = object.get("content").and_then(Value::as_str) else {
                invalid += 1;
                continue;
            };
            if content.trim().is_empty() {
                invalid += 1;
                continue;
            }
            let id = object
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("{task_id}-{index}"));
            let status = object
                .get("status")
                .and_then(Value::as_str)
                .filter(|status| !status.is_empty())
                .unwrap_or("pending");
            todos.push(json!({
                "id": id,
                "content": content,
                "status": status,
            }));
        }
        if !todos.is_empty() {
            let state = if invalid > 0 { "partial" } else { "ok" };
            return (todos, state);
        }
        return (Vec::new(), "invalid");
    }
    (Vec::new(), "none")
}

// ---------------------------------------------------------------------------
// Tasks host MCP provider: only `focus`

pub(crate) struct TasksMcpProvider {
    pub(crate) manager: Arc<xgrass_app::AppManager>,
    pub(crate) app_key: AppKey,
    pub(crate) server: String,
    pub(crate) tasks: Arc<TasksHost>,
    pub(crate) events: crate::events::ChatEventBus,
}

impl TasksMcpProvider {
    pub(crate) fn tool_names(&self) -> Vec<String> {
        vec![format!("mcp__{}__focus", self.server)]
    }
}

impl DynamicTools for TasksMcpProvider {
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        vec![Arc::new(TasksFocusTool {
            manager: self.manager.clone(),
            app_key: self.app_key.clone(),
            server: self.server.clone(),
            tasks: self.tasks.clone(),
            events: self.events.clone(),
        })]
    }
}

struct TasksFocusTool {
    manager: Arc<xgrass_app::AppManager>,
    app_key: AppKey,
    server: String,
    tasks: Arc<TasksHost>,
    events: crate::events::ChatEventBus,
}

#[async_trait]
impl Tool for TasksFocusTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            format!("mcp__{}__focus", self.server),
            "Show the built-in Tasks panel and optionally focus one task by numeric id. Display only: it never returns task text, checklists, history or access tokens.",
            json!({
                "type": "object",
                "properties": {
                    "taskId": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "Positive task id to focus; omit to just bring the Tasks panel forward."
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
        if let Some(unknown) = object.keys().find(|key| key.as_str() != "taskId") {
            return ToolOutcome::failure(
                &name,
                "INVALID_ARGUMENTS",
                format!("unknown argument {unknown:?}"),
            );
        }
        let task_id = match object.get("taskId") {
            None => None,
            Some(value) => match value.as_i64() {
                Some(id) if id > 0 => Some(id),
                _ => {
                    return ToolOutcome::failure(
                        &name,
                        "INVALID_ARGUMENTS",
                        "taskId must be a positive integer",
                    )
                }
            },
        };
        if let Some(id) = task_id {
            match self.tasks.task_exists(id) {
                Ok(true) => {}
                Ok(false) => {
                    return ToolOutcome::failure(
                        &name,
                        "NOT_FOUND",
                        format!("task {id} does not exist"),
                    )
                }
                Err(error) => return ToolOutcome::failure(&name, error.code, error.message),
            }
        }
        // Worker open path first: show_running_app publishes the generic `app`
        // intent and emits the worker `app-open`. Only after that succeeds do
        // we publish the task intent, so the generic intent never overwrites it.
        if let Err(error) = crate::apps::show_running_app_record(
            &self.manager,
            &self.events,
            &self.app_key,
            Some("worker"),
        ) {
            return ToolOutcome::failure(&name, error.code, error.message);
        }
        if let Some(id) = task_id {
            match self
                .manager
                .publish_focus(&self.app_key, "task", &id.to_string())
            {
                Ok(seq) => {
                    ToolOutcome::success(format!("Tasks focus requested (seq {seq}) for task {id}"))
                }
                Err(error) => ToolOutcome::failure(&name, error.code, error.message),
            }
        } else {
            ToolOutcome::success("Tasks focus requested".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::events::ChatEvent;
    use xgrass_harness::session::log_path as session_log_path;
    use xgrass_harness::session::{AppendOptions, Session, SessionHeader, SurfaceOp};

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "xgrass-tasks-host-{label}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn test_session_config(root: &Path) -> SessionStoreConfig {
        SessionStoreConfig::new(root.join("data/sessions"))
    }

    fn write_child_session(root: &Path, workdir: &Path, session_id: &str, turns: &[Value]) {
        let store = test_session_config(root);
        let header = SessionHeader::new(session_id, Some(workdir.to_string_lossy().into_owned()));
        let mut session = Session::create(store, header).unwrap();
        for turn in turns {
            let call_id = format!("{session_id}-call-{}", uuid::Uuid::new_v4().simple());
            let message = Message::assistant(
                vec![ContentBlock::ToolCall {
                    id: call_id.clone(),
                    name: "todo_write".into(),
                    arguments: "{}".into(),
                }],
                "worker",
                "model",
            );
            session
                .append_surface(
                    "assistant/message",
                    json!({ "stopReason": "tool", "message": message }),
                    SurfaceOp::Append,
                )
                .unwrap();
            match turn.get("kind").and_then(Value::as_str) {
                Some("meta") => {
                    session
                        .append(
                            "tool/result",
                            json!({
                                "message": Message::tool_result(&call_id, vec![ContentBlock::text("ok")], false),
                                "meta": { "todos": turn["todos"] },
                            }),
                            AppendOptions::default(),
                        )
                        .unwrap();
                }
                Some("legacy") => {
                    session
                        .append(
                            "tool/result",
                            json!({
                                "message": Message::tool_result(&call_id, vec![ContentBlock::text("ok")], false),
                            }),
                            AppendOptions::default(),
                        )
                        .unwrap();
                    session
                        .append(
                            "todo/write",
                            json!({ "todos": turn["todos"] }),
                            AppendOptions::default(),
                        )
                        .unwrap();
                }
                Some("empty") => {
                    session
                        .append(
                            "tool/result",
                            json!({
                                "message": Message::tool_result(&call_id, vec![ContentBlock::text("ok")], false),
                                "meta": { "todos": [] },
                            }),
                            AppendOptions::default(),
                        )
                        .unwrap();
                }
                _ => {}
            }
        }
        drop(session);
    }

    fn make_manager(root: &Path) -> (Arc<AppTasksHostBox>, ClassStore) {
        let workdir = root.join("work");
        std::fs::create_dir_all(&workdir).unwrap();
        let db = Db::open(&root.join("data/xgrass.db")).unwrap();
        let classes = ClassStore::new(db);
        let (events, _) = crate::events::ChatEventBus::channel(64);
        let host = Arc::new(TasksHost::new(
            classes.clone(),
            root.join("data"),
            workdir,
            events,
        ));
        (Arc::new(AppTasksHostBox(host)), classes)
    }

    // Small wrapper so tests can keep the concrete parser counter.
    struct AppTasksHostBox(Arc<TasksHost>);

    #[tokio::test]
    async fn empty_database_returns_empty_arrays_and_database_shape() {
        let root = temp_root("empty");
        let (host, _classes) = make_manager(&root);
        let board = host.0.board_snapshot().await.unwrap();
        assert_eq!(board["classes"], json!([]));
        assert_eq!(board["subAgents"], json!([]));
        assert_eq!(board["tasks"], json!([]));
        assert!(board.get("data").is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn drafts_join_the_board_only_after_they_start() {
        let root = temp_root("draft");
        let (host, classes) = make_manager(&root);
        let class = classes
            .create_class("worker", "", "", Vec::new(), Vec::new(), Vec::new())
            .unwrap();
        let (draft, _) = classes.ensure_draft_task(class.id, "新任务").unwrap();
        let board = host.0.board_snapshot().await.unwrap();
        assert_eq!(board["tasks"], json!([]));
        assert_eq!(board["subAgents"], json!([]));
        assert!(!host.0.task_exists(draft.id).unwrap());

        classes
            .claim_draft_task(
                draft.id,
                &crate::agent_class::DraftClaim {
                    sub_agent_id: draft.sub_agent_id,
                    task: "写周报",
                    title: "写周报",
                    session_id: "draft-session",
                    model: None,
                },
            )
            .unwrap();
        let board = host.0.board_snapshot().await.unwrap();
        assert_eq!(board["tasks"][0]["id"], draft.id);
        assert_eq!(board["tasks"][0]["title"], "写周报");
        assert!(host.0.task_exists(draft.id).unwrap());
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn attaching_artifacts_does_not_block_empty_board_snapshot() {
        let root = temp_root("noblock");
        let (host, _classes) = make_manager(&root);
        let artifacts =
            Arc::new(crate::artifacts::ArtifactStore::open(&root.join("data")).unwrap());
        host.0.attach_artifacts(Some(artifacts));
        let board = tokio::time::timeout(Duration::from_millis(500), host.0.board_snapshot())
            .await
            .expect("board_snapshot must not wait on session-log backfill")
            .unwrap();
        assert_eq!(board["tasks"], json!([]));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn snapshot_projects_cross_session_tasks_with_missing_parents_and_whitelisted_fields() {
        let root = temp_root("snapshot");
        let (host, classes) = make_manager(&root);
        let class = classes
            .create_class("Research", "desc", "secret prompt", vec![], vec![], vec![])
            .unwrap();
        let sub = classes.create_sub_agent(class.id, "Reader").unwrap();
        let task = classes
            .create_task(class.id, sub.id, "核对资料", None)
            .unwrap();
        let orphan = classes.create_task(999, 888, "orphan task", None).unwrap();
        // Shared parent with another task.
        let second = classes
            .create_task(class.id, sub.id, "second task", None)
            .unwrap();
        classes.set_task_session(task.id, "child-a").unwrap();
        let _ = (task, orphan, second);

        let board = host.0.board_snapshot().await.unwrap();
        let tasks = board["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 3);
        // Ascending id order.
        let ids: Vec<i64> = tasks
            .iter()
            .map(|task| task["id"].as_i64().unwrap())
            .collect();
        assert_eq!(ids, vec![1, 2, 3]);
        // Only projection fields are present.
        let mut keys: Vec<&str> = tasks[0]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort();
        assert_eq!(
            keys,
            vec![
                "classId",
                "createdAt",
                "deliveryCount",
                "error",
                "id",
                "status",
                "subAgentId",
                "summary",
                "task",
                "title",
                "todos",
                "todosState",
                "updatedAt"
            ]
        );
        // Only referenced classes/sub-agents, sorted, deduped.
        assert_eq!(
            board["classes"],
            json!([{ "id": 1, "name": "Research" }, { "id": 999, "name": "class 999" }])
        );
        assert_eq!(
            board["subAgents"],
            json!([
                { "id": 1, "classId": 1, "name": "Reader", "status": "sleeping" },
                { "id": 888, "classId": 999, "name": "sub-agent 888", "status": "deleted" }
            ])
        );
        let text = serde_json::to_string(&board).unwrap();
        assert!(!text.contains("secret prompt"));
        assert!(!text.contains("desc"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn todos_follow_latest_valid_todo_write_meta_and_legacy_fallback() {
        let root = temp_root("todos");
        let (host, classes) = make_manager(&root);
        let class = classes
            .create_class("c", "", "", vec![], vec![], vec![])
            .unwrap();
        let sub = classes.create_sub_agent(class.id, "w").unwrap();
        let now = classes
            .create_task(class.id, sub.id, "multi", None)
            .unwrap();
        let legacy = classes
            .create_task(class.id, sub.id, "legacy", None)
            .unwrap();
        let empty_fallback = classes
            .create_task(class.id, sub.id, "fallback", None)
            .unwrap();
        let bad = classes.create_task(class.id, sub.id, "bad", None).unwrap();
        let workdir = root.join("work");
        classes.set_task_session(now.id, "s-now").unwrap();
        classes.set_task_session(legacy.id, "s-legacy").unwrap();
        classes
            .set_task_session(empty_fallback.id, "s-fallback")
            .unwrap();
        classes.set_task_session(bad.id, "s-missing").unwrap();
        write_child_session(
            &root,
            &workdir,
            "s-now",
            &[
                json!({ "kind": "meta", "todos": [{ "id": "a", "content": "old", "status": "completed" }] }),
                json!({ "kind": "empty", "todos": [] }),
                json!({ "kind": "meta", "todos": [
                    { "id": "x", "content": "first", "status": "completed" },
                    { "content": "no id", "status": "weird" },
                    "bad item"
                ] }),
            ],
        );
        write_child_session(
            &root,
            &workdir,
            "s-legacy",
            &[json!({ "kind": "legacy", "todos": [
                { "id": "l1", "content": "legacy item", "status": "in_progress" }
            ] })],
        );
        write_child_session(
            &root,
            &workdir,
            "s-fallback",
            &[
                json!({ "kind": "meta", "todos": [{ "id": "m", "content": "valid meta", "status": "pending" }] }),
                json!({ "kind": "meta", "todos": [{ "content": 123 }] }),
            ],
        );

        let board = host.0.board_snapshot().await.unwrap();
        let by_id = |id: i64| -> Value {
            board["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|task| task["id"].as_i64() == Some(id))
                .cloned()
                .unwrap()
        };
        let now_todos = by_id(now.id)["todos"].as_array().unwrap().clone();
        assert_eq!(now_todos.len(), 2);
        assert_eq!(now_todos[0]["id"], "x");
        assert_eq!(now_todos[0]["status"], "completed");
        assert_eq!(now_todos[1]["id"], format!("{}-1", now.id));
        assert_eq!(now_todos[1]["content"], "no id");
        assert_eq!(now_todos[1]["status"], "weird");
        // Legacy fallback uses todo/write after meta-less result.
        assert_eq!(by_id(legacy.id)["todos"][0]["content"], "legacy item");
        // The newest executed checklist is an invalid record: report it
        // distinctly and do not resurrect the older valid checklist as done.
        assert_eq!(by_id(empty_fallback.id)["todos"], json!([]));
        assert_eq!(by_id(empty_fallback.id)["todosState"], json!("invalid"));
        assert_eq!(by_id(now.id)["todosState"], json!("partial"));
        // Missing session log yields an empty list without failing others.
        assert_eq!(by_id(bad.id)["todos"], json!([]));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn unchanged_refresh_reuses_cached_history_and_file_change_reparses() {
        let root = temp_root("cache");
        let (host, classes) = make_manager(&root);
        let class = classes
            .create_class("c", "", "", vec![], vec![], vec![])
            .unwrap();
        let sub = classes.create_sub_agent(class.id, "w").unwrap();
        let task = classes
            .create_task(class.id, sub.id, "cached", None)
            .unwrap();
        let workdir = root.join("work");
        classes.set_task_session(task.id, "s-cache").unwrap();
        write_child_session(
            &root,
            &workdir,
            "s-cache",
            &[json!({ "kind": "meta", "todos": [
                { "id": "a", "content": "one", "status": "pending" }
            ] })],
        );
        assert_eq!(host.0.parse_count(), 0);
        let first = host.0.board_snapshot().await.unwrap();
        assert_eq!(first["tasks"][0]["todos"][0]["content"], "one");
        assert_eq!(host.0.parse_count(), 1);
        let second = host.0.board_snapshot().await.unwrap();
        assert_eq!(second, first);
        assert_eq!(
            host.0.parse_count(),
            1,
            "unchanged refresh must not re-parse history"
        );

        // Updating only the todo in the same child session is picked up even
        // though the task row's updatedAt did not change.
        let store = test_session_config(&root);
        let path = session_log_path(&store, Some(&workdir.to_string_lossy()), "s-cache");
        let mut session =
            Session::open(store, Some(&workdir.to_string_lossy()), "s-cache").unwrap();
        let events = session.events().to_vec();
        let mut call_id = String::new();
        for event in events.iter().rev() {
            if event.kind == "assistant/message" {
                if let Some(message) = event.data.get("message") {
                    if let Ok(Message::Assistant { content, .. }) =
                        serde_json::from_value::<Message>(message.clone())
                    {
                        if let Some(ContentBlock::ToolCall { id, .. }) = content.last() {
                            call_id = id.clone();
                            break;
                        }
                    }
                }
            }
        }
        session
            .append_surface(
                "assistant/message",
                json!({
                    "stopReason": "tool",
                    "message": Message::assistant(
                        vec![ContentBlock::ToolCall { id: "c-new".into(), name: "todo_write".into(), arguments: "{}".into() }],
                        "worker",
                        "model",
                    ),
                }),
                SurfaceOp::Append,
            )
            .unwrap();
        let _ = call_id;
        session
            .append(
                "tool/result",
                json!({
                    "message": Message::tool_result("c-new", vec![ContentBlock::text("ok")], false),
                    "meta": { "todos": [{ "id": "a", "content": "changed content longer", "status": "completed" }] },
                }),
                AppendOptions::default(),
            )
            .unwrap();
        drop(session);
        assert!(path.exists());
        let third = host.0.board_snapshot().await.unwrap();
        assert_eq!(
            third["tasks"][0]["todos"][0]["content"],
            "changed content longer"
        );
        assert_eq!(third["tasks"][0]["todos"][0]["status"], "completed");
        assert_eq!(host.0.parse_count(), 2);

        // Configuration switch (workdir) invalidates cached checklists.
        let other_work = root.join("work2");
        std::fs::create_dir_all(&other_work).unwrap();
        host.0.update_config(&root.join("data"), &other_work);
        let fourth = host.0.board_snapshot().await.unwrap();
        assert_eq!(fourth["tasks"][0]["todos"], json!([]));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn tasks_focus_mcp_validates_arguments_opens_worker_ui_and_publishes_final_intent() {
        let root = temp_root("mcp");
        let workdir = root.join("work");
        std::fs::create_dir_all(&workdir).unwrap();
        let builtin = root.join("builtin");
        let app = builtin.join("tasks").join("app");
        std::fs::create_dir_all(app.join("ui")).unwrap();
        std::fs::write(
            app.join("app.json"),
            serde_json::to_string_pretty(&json!({
                "id": "tasks",
                "name": "Tasks",
                "version": "0.1.0",
                "channel": "release",
                "category": "system",
                "multiInstance": false,
                "ui": { "type": "static", "entry": "ui/index.html" },
                "host": { "tasks": true },
                "mcp": [{ "name": "tasks", "command": "host", "args": [] }]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(app.join("ui/index.html"), "<h1>tasks</h1>").unwrap();
        let manager = xgrass_app::AppManager::start_with_gateway(
            xgrass_app::AppConfig::new(root.join("home/apps"), workdir.clone())
                .with_builtin_apps(&builtin),
        )
        .await
        .unwrap();
        let db = Db::open(&root.join("data/xgrass.db")).unwrap();
        let classes = ClassStore::new(db);
        let class = classes
            .create_class("Research", "", "", vec![], vec![], vec![])
            .unwrap();
        let sub = classes.create_sub_agent(class.id, "Reader").unwrap();
        let task = classes
            .create_task(class.id, sub.id, "secret task text", None)
            .unwrap();
        let (chat_events, _) = crate::events::ChatEventBus::channel(64);
        let tasks = Arc::new(TasksHost::new(
            classes.clone(),
            root.join("data"),
            workdir.clone(),
            chat_events.clone(),
        ));
        manager.attach_tasks(tasks.clone());
        let key = AppKey::release("tasks");
        manager.start(&key).await.unwrap();
        let provider = TasksMcpProvider {
            manager: manager.clone(),
            app_key: key.clone(),
            server: "app-tasks-tasks".into(),
            tasks,
            events: chat_events.clone(),
        };
        let mut chat_rx = chat_events.subscribe();
        assert_eq!(
            provider.tool_names(),
            vec!["mcp__app-tasks-tasks__focus".to_string()]
        );
        let tools = provider.tools();
        assert_eq!(tools.len(), 1);
        let tool = tools[0].clone();
        let schema = tool.schema();
        assert_eq!(schema.name, "mcp__app-tasks-tasks__focus");
        assert_eq!(schema.parameters["properties"]["taskId"]["type"], "integer");
        assert_eq!(schema.parameters["additionalProperties"], false);
        assert!(schema.name.ends_with("__focus"));
        assert!(!schema.description.contains("write"));
        let ctx = ToolContext {
            call_id: "call-1".into(),
            cwd: workdir.clone(),
            host: Arc::new(xgrass_harness::host::StdHostFs::new(&workdir)),
            shell: Arc::new(xgrass_harness::host::StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        };

        // Invalid arguments and missing tasks never open the window or focus.
        for bad in [
            json!([]),
            json!({ "taskId": "1" }),
            json!({ "taskId": 1.5 }),
            json!({ "taskId": -1 }),
            json!({ "taskId": 0 }),
            json!({ "taskId": true }),
            json!({ "taskId": null }),
            json!({ "taskId": 1, "extra": true }),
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
                    .is_err(),
                "invalid args must not emit app-open: {bad}"
            );
            assert!(manager
                .wait_focus(&key, 0, Duration::from_millis(20))
                .await
                .is_none());
        }
        let missing = tool.execute(&ctx, json!({ "taskId": task.id + 999 })).await;
        assert!(missing.is_error);
        assert_eq!(missing.error.expect("error").code, "NOT_FOUND");
        assert!(
            tokio::time::timeout(Duration::from_millis(30), chat_rx.recv())
                .await
                .is_err()
        );
        assert!(manager
            .wait_focus(&key, 0, Duration::from_millis(20))
            .await
            .is_none());

        // focus() without taskId only brings the Tasks app forward.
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
        assert_eq!(app["app"]["key"], "release:tasks");
        let intent = manager
            .wait_focus(&key, 0, Duration::from_millis(200))
            .await
            .expect("app focus intent");
        assert_eq!(intent.kind, "app");
        assert_eq!(intent.id, "release:tasks");
        let seq_after_app = intent.seq;

        // focus({taskId}) opens through the same worker path first, then
        // publishes the task intent so the generic app intent cannot win.
        let focused = tool.execute(&ctx, json!({ "taskId": task.id })).await;
        assert!(!focused.is_error);
        let event = tokio::time::timeout(Duration::from_millis(500), chat_rx.recv())
            .await
            .unwrap()
            .unwrap();
        let ChatEvent::AppOpen { app, source } = event else {
            panic!("expected worker app-open");
        };
        assert_eq!(source.as_deref(), Some("worker"));
        assert_eq!(app["app"]["key"], "release:tasks");
        let intent = manager
            .wait_focus(&key, seq_after_app, Duration::from_millis(200))
            .await
            .expect("task focus intent");
        assert_eq!(intent.kind, "task");
        assert_eq!(intent.id, task.id.to_string());
        // The worker open path published `app` first (seq + 1); the task intent
        // must be published afterwards (seq + 2) so it wins as the latest.
        assert_eq!(intent.seq, seq_after_app + 2);
        // Tool results never leak task text, tokens, URLs or rendering claims.
        let text = focused
            .content
            .iter()
            .filter_map(ContentBlock::as_text)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!text.contains("secret task text"), "{text}");
        assert!(!text.contains("http://"), "{text}");
        assert!(!text.contains("tasksAccess"), "{text}");
        assert!(!text.to_lowercase().contains("rendered"), "{text}");

        // A stopped app makes the already-injected tool fail cleanly without
        // emitting a new open or focus intent.
        manager.stop(&key).await.unwrap();
        let stopped = tool.execute(&ctx, json!({})).await;
        assert!(stopped.is_error);
        assert_eq!(stopped.error.expect("error").code, "app_stopped");
        assert!(
            tokio::time::timeout(Duration::from_millis(30), chat_rx.recv())
                .await
                .is_err()
        );
        assert!(manager
            .wait_focus(&key, intent.seq, Duration::from_millis(20))
            .await
            .is_none());
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn explicit_clear_summary_error_and_delivery_counts_are_projected() {
        let root = temp_root("display");
        let (host, classes) = make_manager(&root);
        let workdir = root.join("work");
        let class = classes
            .create_class("c", "", "", vec![], vec![], vec![])
            .unwrap();
        let sub = classes.create_sub_agent(class.id, "w").unwrap();
        let clear = classes
            .create_task(class.id, sub.id, "clear me", None)
            .unwrap();
        let done = classes
            .create_task(class.id, sub.id, "finish me", None)
            .unwrap();
        let failed = classes
            .create_task(class.id, sub.id, "fail me", None)
            .unwrap();
        classes.set_task_session(clear.id, "s-clear").unwrap();
        classes.set_task_session(done.id, "s-done").unwrap();
        classes.set_task_session(failed.id, "s-fail").unwrap();
        classes.set_task_status(done.id, "completed").unwrap();
        classes.set_task_status(failed.id, "failed").unwrap();
        write_child_session(
            &root,
            &workdir,
            "s-clear",
            &[
                json!({ "kind": "meta", "todos": [{ "id": "a", "content": "old", "status": "completed" }] }),
                json!({ "kind": "empty", "todos": [] }),
            ],
        );
        let store = test_session_config(&root);
        let header = SessionHeader::new("s-done", Some(workdir.to_string_lossy().into_owned()));
        let mut done_session = Session::create(store.clone(), header).unwrap();
        done_session
            .append(
                "subagent/summary",
                json!({ "title": "季度总结", "summary": "## 结论\n已完成全部核对 [1]", "files": [] }),
                AppendOptions::default(),
            )
            .unwrap();
        drop(done_session);
        let header = SessionHeader::new("s-fail", Some(workdir.to_string_lossy().into_owned()));
        let mut fail_session = Session::create(store, header).unwrap();
        fail_session
            .append(
                "turn/end",
                json!({ "reason": { "kind": "error", "error": { "code": "TRANSPORT", "message": "network down" } } }),
                AppendOptions::default(),
            )
            .unwrap();
        drop(fail_session);
        // Delivery counts come from the workspace artifact catalog.
        std::fs::create_dir_all(workdir.join("tasks").join(done.id.to_string())).unwrap();
        std::fs::write(
            workdir
                .join("tasks")
                .join(done.id.to_string())
                .join("report.md"),
            "# x",
        )
        .unwrap();
        let artifacts =
            Arc::new(crate::artifacts::ArtifactStore::open(&root.join("data")).unwrap());
        artifacts.record_delivery(
            &workdir,
            &workdir.join("tasks").join(done.id.to_string()),
            done.id,
            "s-done",
            "delivery-1",
            &[json!({ "path": workdir.join("tasks").join(done.id.to_string()).join("report.md").to_string_lossy() })],
        );
        host.0.attach_artifacts(Some(artifacts));
        let board = host.0.board_snapshot().await.unwrap();
        let by_id = |id: i64| -> Value {
            board["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|task| task["id"].as_i64() == Some(id))
                .cloned()
                .unwrap()
        };
        assert_eq!(by_id(clear.id)["todos"], json!([]));
        assert_eq!(by_id(clear.id)["todosState"], json!("cleared"));
        assert_eq!(by_id(done.id)["title"], json!("季度总结"));
        assert_eq!(by_id(done.id)["summary"], json!("结论 已完成全部核对 [1]"));
        assert_eq!(by_id(done.id)["deliveryCount"], json!(1));
        assert_eq!(by_id(failed.id)["error"], json!("network down"));
        // A session with no readable log is distinct from an explicit clear.
        let missing = classes
            .create_task(class.id, sub.id, "missing", None)
            .unwrap();
        classes.set_task_session(missing.id, "s-missing").unwrap();
        let board = host.0.board_snapshot().await.unwrap();
        let missing_task = board["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|task| task["id"].as_i64() == Some(missing.id))
            .cloned()
            .unwrap();
        assert_eq!(missing_task["todosState"], json!("unavailable"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn invalidation_notifications_coalesce_and_ignore_token_deltas() {
        let root = temp_root("events");
        let workdir = root.join("work");
        std::fs::create_dir_all(&workdir).unwrap();
        let db = Db::open(&root.join("data/xgrass.db")).unwrap();
        let classes = ClassStore::new(db);
        let (events, _) = crate::events::ChatEventBus::channel(64);
        let host = TasksHost::new(classes, root.join("data"), workdir, events.clone());
        let mut invalidations = host.subscribe_changes("release:tasks").unwrap();
        // Token deltas never invalidate.
        events
            .send(ChatEvent::Subagent {
                agent: json!({ "event": "text-delta", "text": "x" }),
            })
            .unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(220), invalidations.recv())
                .await
                .is_err()
        );
        // A burst of relevant events coalesces into one notification.
        for _ in 0..5 {
            events
                .send(ChatEvent::SubagentSummary {
                    agent: json!({ "taskId": 1 }),
                })
                .unwrap();
        }
        tokio::time::timeout(Duration::from_millis(500), invalidations.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(250), invalidations.recv())
                .await
                .is_err()
        );
        drop(host);
        let _ = std::fs::remove_dir_all(root);
    }
}
