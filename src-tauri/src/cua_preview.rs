//! Desktop CUA live window preview (Windows WGC / macOS ScreenCaptureKit).
//!
//! The harness sends only window target/clear metadata over a private named
//! pipe (never pixels). The Tauri host validates that the event came from the
//! local sidecar pipe, creates a random short-lived preview ID, starts the
//! native WGC capture helper for that window and keeps only the newest JPEG
//! frame per preview in memory. The webview receives preview IDs and revision
//! numbers through Tauri events and fetches pixels through the private
//! `cua-preview` protocol; it never sees or sends raw HWND/PID values.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
#[cfg(windows)]
use tauri::Manager;
use tauri::{AppHandle, Emitter, State};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::Mutex;

pub const PROTOCOL: &str = "cua-preview";
const UPDATED_EVENT: &str = "cua-preview-updated";
const MAX_PREVIEWS: usize = 3;
const MAX_HELPER_RESTARTS: u32 = 8;
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const DEFAULT_MAX_EDGE: u32 = 360;

fn json_f64(value: &Value, key: &str) -> Option<f64> {
    value
        .get(key)
        .and_then(Value::as_f64)
        .or_else(|| value.get(key).and_then(Value::as_i64).map(|n| n as f64))
}

fn parse_preview_pointer(cursor: &Value, rect: &Value) -> Option<PreviewPointer> {
    if cursor.is_null() || !cursor.is_object() {
        return None;
    }
    let sequence = json_f64(cursor, "sequence")? as u64;
    if sequence == 0 {
        return None;
    }
    Some(PreviewPointer {
        sequence,
        started_at: json_f64(cursor, "startedAt").unwrap_or(0.0),
        reduced_motion: cursor
            .get("reducedMotion")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        from_x: json_f64(cursor, "fromX").unwrap_or(0.0),
        from_y: json_f64(cursor, "fromY").unwrap_or(0.0),
        x: json_f64(cursor, "x")?,
        y: json_f64(cursor, "y")?,
        to_x: json_f64(cursor, "toX").unwrap_or_else(|| json_f64(cursor, "x").unwrap_or(0.0)),
        to_y: json_f64(cursor, "toY").unwrap_or_else(|| json_f64(cursor, "y").unwrap_or(0.0)),
        travel_ms: json_f64(cursor, "travelMs").unwrap_or(0.0),
        drag_ms: json_f64(cursor, "dragMs").unwrap_or(0.0),
        clicks: json_f64(cursor, "clicks").unwrap_or(0.0) as u32,
        hold_ms: json_f64(cursor, "holdMs").unwrap_or(0.0),
        source_width: json_f64(rect, "width").unwrap_or(0.0),
        source_height: json_f64(rect, "height").unwrap_or(0.0),
    })
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewPointer {
    pub sequence: u64,
    pub started_at: f64,
    pub reduced_motion: bool,
    pub from_x: f64,
    pub from_y: f64,
    pub x: f64,
    pub y: f64,
    pub to_x: f64,
    pub to_y: f64,
    pub travel_ms: f64,
    pub drag_ms: f64,
    pub clicks: u32,
    pub hold_ms: f64,
    pub source_width: f64,
    pub source_height: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewView {
    pub id: String,
    pub task_id: i64,
    pub app_name: String,
    pub title: String,
    pub width: u32,
    pub height: u32,
    /// starting | live | error
    pub state: String,
    pub reason: Option<String>,
    pub revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pointer: Option<PreviewPointer>,
}

struct HelperHandle {
    child: Child,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    reader: tokio::task::JoinHandle<()>,
}

struct Entry {
    id: String,
    key: String,
    task_id: i64,
    app_name: String,
    window_id: String,
    title: String,
    width: u32,
    height: u32,
    state: String,
    reason: Option<String>,
    frame: Option<Arc<Vec<u8>>>,
    revision: u64,
    last_activity: Instant,
    max_edge: u32,
    visible: bool,
    helper_token: String,
    helper: Option<HelperHandle>,
    pointer: Option<PreviewPointer>,
    restarts: u32,
}

impl Entry {
    fn view(&self) -> PreviewView {
        PreviewView {
            id: self.id.clone(),
            task_id: self.task_id,
            app_name: self.app_name.clone(),
            title: self.title.clone(),
            width: self.width,
            height: self.height,
            state: self.state.clone(),
            reason: self.reason.clone(),
            revision: self.revision,
            pointer: self.pointer.clone(),
        }
    }
}

struct Inner {
    entries: HashMap<String, Entry>,
    dismissed: HashSet<String>,
    pending_restarts: Vec<String>,
}

#[derive(Clone)]
pub struct CuaPreviewManager {
    app: AppHandle,
    inner: Arc<Mutex<Inner>>,
}

impl CuaPreviewManager {
    fn new(app: AppHandle) -> Self {
        Self {
            app,
            inner: Arc::new(Mutex::new(Inner {
                entries: HashMap::new(),
                dismissed: HashSet::new(),
                pending_restarts: Vec::new(),
            })),
        }
    }

    async fn views(&self) -> Vec<PreviewView> {
        let inner = self.inner.lock().await;
        let mut views: Vec<PreviewView> = inner.entries.values().map(Entry::view).collect();
        views.sort_by(|a, b| a.id.cmp(&b.id));
        views
    }

    async fn emit_update(&self) {
        let views = self.views().await;
        let _ = self.app.emit(UPDATED_EVENT, &views);
    }

    pub(crate) async fn reset_session(&self) {
        let mut inner = self.inner.lock().await;
        let helpers: Vec<Entry> = inner.entries.drain().map(|(_, entry)| entry).collect();
        inner.dismissed.clear();
        drop(inner);
        for mut entry in helpers {
            if let Some(helper) = entry.helper.take() {
                helper.reader.abort();
                let mut stdin = helper.stdin.lock().await;
                if let Some(mut pipe) = stdin.take() {
                    let _ = pipe.write_all(b"{\"method\":\"quit\"}\n").await;
                }
                drop(stdin);
                drop(helper.child);
            }
        }
        self.emit_update().await;
    }

    async fn handle_event(&self, value: Value) {
        match value.get("event").and_then(Value::as_str) {
            Some("target") => {
                let Some(window_id) = value
                    .get("windowId")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                else {
                    return;
                };
                if !window_id.chars().all(|c| c.is_ascii_digit()) {
                    return;
                }
                let task_id = value.get("taskId").and_then(Value::as_i64).unwrap_or(0);
                let app_name = value
                    .get("appName")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let key = format!("{task_id}:{window_id}");
                let mut evicted = Vec::new();
                let id = {
                    let mut inner = self.inner.lock().await;
                    if inner.dismissed.contains(&key) {
                        return;
                    }
                    if let Some(existing) =
                        inner.entries.values_mut().find(|entry| entry.key == key)
                    {
                        existing.last_activity = Instant::now();
                        if !app_name.is_empty() && existing.app_name != app_name {
                            existing.app_name = app_name;
                            let view = existing.view();
                            drop(inner);
                            let _ = self.app.emit(UPDATED_EVENT, &self.views().await);
                            let _ = view;
                            return;
                        }
                        return;
                    }
                    while inner.entries.len() >= MAX_PREVIEWS {
                        if let Some((old_id, _)) = inner
                            .entries
                            .iter()
                            .min_by_key(|(_, entry)| entry.last_activity)
                            .map(|(id, entry)| (id.clone(), entry.last_activity))
                        {
                            if let Some(entry) = inner.entries.remove(&old_id) {
                                evicted.push(entry);
                            }
                        } else {
                            break;
                        }
                    }
                    let id = format!("p{}", &uuid::Uuid::new_v4().simple().to_string()[..16]);
                    inner.entries.insert(
                        id.clone(),
                        Entry {
                            id: id.clone(),
                            key,
                            task_id,
                            app_name,
                            window_id,
                            title: String::new(),
                            width: 16,
                            height: 9,
                            state: "starting".into(),
                            reason: None,
                            frame: None,
                            revision: 0,
                            last_activity: Instant::now(),
                            max_edge: DEFAULT_MAX_EDGE,
                            visible: true,
                            helper_token: String::new(),
                            helper: None,
                            pointer: None,
                            restarts: 0,
                        },
                    );
                    id
                };
                for mut entry in evicted {
                    if let Some(helper) = entry.helper.take() {
                        helper.reader.abort();
                        let mut stdin = helper.stdin.lock().await;
                        if let Some(mut pipe) = stdin.take() {
                            let _ = pipe.write_all(b"{\"method\":\"quit\"}\n").await;
                        }
                        drop(stdin);
                        drop(helper.child);
                    }
                }
                self.start_helper(&id).await;
                self.emit_update().await;
            }
            Some("clear") => {
                let task_id = value.get("taskId").and_then(Value::as_i64);
                let removed: Vec<Entry> = {
                    let mut inner = self.inner.lock().await;
                    let ids: Vec<String> = inner
                        .entries
                        .iter()
                        .filter(|(_, entry)| task_id.map_or(true, |task| entry.task_id == task))
                        .map(|(id, _)| id.clone())
                        .collect();
                    ids.into_iter()
                        .filter_map(|id| inner.entries.remove(&id))
                        .collect()
                };
                for mut entry in removed {
                    if let Some(helper) = entry.helper.take() {
                        helper.reader.abort();
                        let mut stdin = helper.stdin.lock().await;
                        if let Some(mut pipe) = stdin.take() {
                            let _ = pipe.write_all(b"{\"method\":\"quit\"}\n").await;
                        }
                        drop(stdin);
                        drop(helper.child);
                    }
                }
                self.emit_update().await;
            }
            Some("pointer") => {
                let Some(window_id) = value
                    .get("windowId")
                    .and_then(|id| {
                        id.as_str()
                            .map(str::to_string)
                            .or_else(|| id.as_i64().map(|n| n.to_string()))
                            .or_else(|| id.as_u64().map(|n| n.to_string()))
                    })
                    .map(|id| id.trim().to_string())
                    .filter(|id| !id.is_empty())
                else {
                    return;
                };
                let task_id = value.get("taskId").and_then(Value::as_i64).unwrap_or(0);
                let key = format!("{task_id}:{window_id}");
                let pointer = parse_preview_pointer(
                    value.get("cursor").unwrap_or(&Value::Null),
                    value.get("rect").unwrap_or(&Value::Null),
                );
                {
                    let mut inner = self.inner.lock().await;
                    let Some(entry) = inner.entries.values_mut().find(|entry| entry.key == key)
                    else {
                        return;
                    };
                    entry.pointer = pointer;
                    entry.last_activity = Instant::now();
                }
                self.emit_update().await;
            }
            _ => {}
        }
    }

    fn helper_path(&self) -> Result<std::path::PathBuf, String> {
        let runtime = crate::sidecar::resolve_sidecar_resource_dir(&self.app, "cua-runtime")
            .ok_or_else(|| "preview_unavailable".to_string())?;
        #[cfg(windows)]
        let helper = runtime.join("native").join("xgrass-preview-helper.exe");
        #[cfg(not(windows))]
        let helper = runtime.join("native").join("xgrass-preview-helper");
        if helper.is_file() {
            Ok(helper)
        } else {
            Err("preview_unavailable".into())
        }
    }

    async fn start_helper(&self, id: &str) {
        let (window_id, max_edge, visible) = {
            let inner = self.inner.lock().await;
            let Some(entry) = inner.entries.get(id) else {
                return;
            };
            (entry.window_id.clone(), entry.max_edge, entry.visible)
        };
        let helper_path = match self.helper_path() {
            Ok(path) => path,
            Err(reason) => {
                self.mark_error(id, &reason).await;
                return;
            }
        };
        let token = uuid::Uuid::new_v4().simple().to_string();
        {
            let mut inner = self.inner.lock().await;
            let Some(entry) = inner.entries.get_mut(id) else {
                return;
            };
            entry.helper_token = token.clone();
        }
        let mut command = Command::new(&helper_path);
        command
            .arg(&window_id)
            .arg("15")
            .arg(max_edge.clamp(120, 1440).to_string())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            command.creation_flags(0x0800_0000);
        }
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(_) => {
                self.mark_error(id, "preview_unavailable").await;
                return;
            }
        };
        let mut stdin = child.stdin.take();
        if let Some(pipe) = stdin.as_mut() {
            let _ = pipe
                .write_all(format!("{{\"method\":\"visible\",\"visible\":{visible}}}\n").as_bytes())
                .await;
            let _ = pipe.flush().await;
        }
        let stdin = Arc::new(Mutex::new(stdin));
        let stdout = child.stdout.take();
        let manager = self.clone();
        let id_owned = id.to_string();
        let token_owned = token.clone();
        let reader = tokio::spawn(async move {
            let Some(mut stdout) = stdout else {
                manager.mark_error(&id_owned, "preview_unavailable").await;
                return;
            };
            loop {
                let mut header = [0u8; 5];
                if stdout.read_exact(&mut header).await.is_err() {
                    break;
                }
                let kind = header[0];
                let length =
                    u32::from_le_bytes([header[1], header[2], header[3], header[4]]) as usize;
                if length > 4 * 1024 * 1024 {
                    break;
                }
                let mut payload = vec![0u8; length];
                if stdout.read_exact(&mut payload).await.is_err() {
                    break;
                }
                match kind {
                    1 => {
                        if let Ok(value) = serde_json::from_slice::<Value>(&payload) {
                            match value.get("event").and_then(Value::as_str) {
                                Some("ready") => {
                                    let title = value
                                        .get("title")
                                        .and_then(Value::as_str)
                                        .unwrap_or_default()
                                        .to_string();
                                    let width =
                                        value.get("width").and_then(Value::as_u64).unwrap_or(16)
                                            as u32;
                                    let height =
                                        value.get("height").and_then(Value::as_u64).unwrap_or(9)
                                            as u32;
                                    let mut inner = manager.inner.lock().await;
                                    if let Some(entry) = inner.entries.get_mut(&id_owned) {
                                        if entry.helper_token == token_owned {
                                            entry.title = title;
                                            entry.width = width.max(1);
                                            entry.height = height.max(1);
                                        }
                                    }
                                }
                                Some("error") => {
                                    let reason = value
                                        .get("code")
                                        .and_then(Value::as_str)
                                        .or_else(|| value.get("message").and_then(Value::as_str))
                                        .unwrap_or("capture_failed")
                                        .to_string();
                                    let had_frames = {
                                        let inner = manager.inner.lock().await;
                                        inner.entries.get(&id_owned).is_some_and(|entry| {
                                            entry.helper_token == token_owned && entry.revision > 0
                                        })
                                    };
                                    if had_frames {
                                        break;
                                    }
                                    manager.mark_error(&id_owned, &reason).await;
                                    return;
                                }
                                _ => {}
                            }
                        }
                    }
                    2 if payload.len() > 8 => {
                        let width =
                            u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
                        let height =
                            u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
                        let jpeg = payload.split_off(8);
                        if jpeg.len() >= 2 && jpeg[0] == 0xFF && jpeg[1] == 0xD8 {
                            let mut inner = manager.inner.lock().await;
                            if let Some(entry) = inner.entries.get_mut(&id_owned) {
                                if entry.helper_token == token_owned {
                                    entry.frame = Some(Arc::new(jpeg));
                                    entry.width = width.max(1);
                                    entry.height = height.max(1);
                                    entry.revision = entry.revision.wrapping_add(1);
                                    entry.state = "live".into();
                                    entry.reason = None;
                                    entry.restarts = 0;
                                }
                            }
                            drop(inner);
                            let _ = manager.app.emit(UPDATED_EVENT, &manager.views().await);
                        }
                    }
                    _ => {}
                }
            }
            // Helper stdout closed. Chrome (and other GPU apps) often tear
            // down the capture item on navigate/resize; restart while the
            // preview is still held instead of treating that as a hard fail.
            let mut child = None;
            {
                let mut inner = manager.inner.lock().await;
                if let Some(entry) = inner.entries.get_mut(&id_owned) {
                    if entry.helper_token == token_owned {
                        if let Some(helper) = entry.helper.take() {
                            child = Some(helper.child);
                        }
                    }
                }
            }
            let status = if let Some(mut child) = child {
                match tokio::time::timeout(Duration::from_millis(1500), child.wait()).await {
                    Ok(Ok(status)) => Some(status),
                    _ => {
                        let _ = child.start_kill();
                        child.wait().await.ok()
                    }
                }
            } else {
                None
            };
            let mut restart = false;
            {
                let mut inner = manager.inner.lock().await;
                let snapshot = inner.entries.get(&id_owned).map(|entry| {
                    (
                        entry.helper_token == token_owned,
                        entry.revision,
                        entry.restarts,
                    )
                });
                match snapshot {
                    None => {}
                    Some((false, _, _)) => return,
                    Some((true, revision, restarts)) => {
                        let clean = status.is_some_and(|code| code.success());
                        if revision == 0 {
                            if clean {
                                inner.entries.remove(&id_owned);
                            } else if let Some(entry) = inner.entries.get_mut(&id_owned) {
                                entry.state = "error".into();
                                entry.reason = Some("capture_failed".into());
                                entry.frame = None;
                            }
                        } else if clean {
                            inner.entries.remove(&id_owned);
                        } else if restarts < MAX_HELPER_RESTARTS {
                            if let Some(entry) = inner.entries.get_mut(&id_owned) {
                                entry.restarts = restarts.saturating_add(1);
                            }
                            restart = true;
                        } else if let Some(entry) = inner.entries.get_mut(&id_owned) {
                            entry.state = "error".into();
                            entry.reason = Some("capture_failed".into());
                        }
                    }
                }
            }
            if restart {
                let mut inner = manager.inner.lock().await;
                if inner.entries.contains_key(&id_owned)
                    && !inner
                        .pending_restarts
                        .iter()
                        .any(|pending| pending == &id_owned)
                {
                    inner.pending_restarts.push(id_owned.clone());
                }
            }
            let _ = manager.app.emit(UPDATED_EVENT, &manager.views().await);
        });
        let mut inner = self.inner.lock().await;
        if let Some(entry) = inner.entries.get_mut(id) {
            if entry.helper_token != token {
                reader.abort();
                drop(child);
                return;
            }
            if let Some(previous) = entry.helper.replace(HelperHandle {
                child,
                stdin,
                reader,
            }) {
                previous.reader.abort();
                drop(previous.child);
            }
        } else {
            // Preview was dismissed/cleared while the helper was spawning.
            reader.abort();
            drop(child);
        }
    }

    async fn mark_error(&self, id: &str, reason: &str) {
        let mut inner = self.inner.lock().await;
        if let Some(entry) = inner.entries.get_mut(id) {
            entry.state = "error".into();
            entry.reason = Some(reason.to_string());
            entry.frame = None;
        }
        drop(inner);
        let _ = self.app.emit(UPDATED_EVENT, &self.views().await);
    }

    async fn close(&self, id: &str) -> bool {
        let removed = {
            let mut inner = self.inner.lock().await;
            let entry = inner.entries.remove(id);
            if let Some(entry) = entry.as_ref() {
                inner.dismissed.insert(entry.key.clone());
            }
            entry
        };
        if let Some(mut entry) = removed {
            if let Some(helper) = entry.helper.take() {
                helper.reader.abort();
                let mut stdin = helper.stdin.lock().await;
                if let Some(mut pipe) = stdin.take() {
                    let _ = pipe.write_all(b"{\"method\":\"quit\"}\n").await;
                }
                drop(stdin);
                drop(helper.child);
            }
            self.emit_update().await;
            true
        } else {
            false
        }
    }

    async fn retry(&self, id: &str) {
        let should_start = {
            let mut inner = self.inner.lock().await;
            match inner.entries.get_mut(id) {
                Some(entry) => {
                    if let Some(helper) = entry.helper.take() {
                        helper.reader.abort();
                        drop(helper.child);
                    }
                    entry.state = "starting".into();
                    entry.reason = None;
                    entry.frame = None;
                    entry.restarts = 0;
                    entry.last_activity = Instant::now();
                    true
                }
                None => false,
            }
        };
        if should_start {
            self.start_helper(id).await;
            self.emit_update().await;
        }
    }

    async fn set_visible(&self, id: &str, visible: bool) {
        let stdin = {
            let mut inner = self.inner.lock().await;
            match inner.entries.get_mut(id) {
                Some(entry) => {
                    entry.visible = visible;
                    entry.helper.as_ref().map(|helper| helper.stdin.clone())
                }
                None => None,
            }
        };
        if let Some(stdin) = stdin {
            let mut guard = stdin.lock().await;
            if let Some(pipe) = guard.as_mut() {
                let _ = pipe
                    .write_all(
                        format!("{{\"method\":\"visible\",\"visible\":{visible}}}\n").as_bytes(),
                    )
                    .await;
                let _ = pipe.flush().await;
            }
        }
    }

    async fn set_max_edge(&self, id: &str, max_edge: u32) {
        let edge = max_edge.clamp(240, 720);
        let stdin = {
            let mut inner = self.inner.lock().await;
            match inner.entries.get_mut(id) {
                Some(entry) => {
                    if entry.max_edge == edge {
                        return;
                    }
                    entry.max_edge = edge;
                    entry.helper.as_ref().map(|helper| helper.stdin.clone())
                }
                None => None,
            }
        };
        if let Some(stdin) = stdin {
            let mut guard = stdin.lock().await;
            if let Some(pipe) = guard.as_mut() {
                let _ = pipe
                    .write_all(format!("{{\"method\":\"resize\",\"maxEdge\":{edge}}}\n").as_bytes())
                    .await;
                let _ = pipe.flush().await;
            }
        }
    }

    async fn frame(&self, id: &str) -> Option<Arc<Vec<u8>>> {
        let inner = self.inner.lock().await;
        inner.entries.get(id).and_then(|entry| entry.frame.clone())
    }

    async fn reclaim_host_foreground(&self) {
        #[cfg(windows)]
        {
            let targets = {
                let inner = self.inner.lock().await;
                inner
                    .entries
                    .values()
                    .filter_map(|entry| entry.window_id.parse::<isize>().ok())
                    .collect::<Vec<_>>()
            };
            if targets.is_empty() {
                return;
            }
            keep_host_above_targets(&self.app, &targets);
        }
    }

    async fn drain_restarts(&self) {
        let ids = {
            let mut inner = self.inner.lock().await;
            std::mem::take(&mut inner.pending_restarts)
                .into_iter()
                .filter(|id| {
                    inner
                        .entries
                        .get(id)
                        .is_some_and(|entry| entry.helper.is_none())
                })
                .collect::<Vec<_>>()
        };
        for id in ids {
            self.start_helper(&id).await;
        }
    }

    async fn gc(&self) {
        let removed: Vec<Entry> = {
            let mut inner = self.inner.lock().await;
            let expired: Vec<String> = inner
                .entries
                .iter()
                .filter(|(_, entry)| entry.last_activity.elapsed() >= IDLE_TIMEOUT)
                .map(|(id, _)| id.clone())
                .collect();
            expired
                .into_iter()
                .filter_map(|id| inner.entries.remove(&id))
                .collect()
        };
        if !removed.is_empty() {
            for mut entry in removed {
                if let Some(helper) = entry.helper.take() {
                    helper.reader.abort();
                    drop(helper.child);
                }
            }
            self.emit_update().await;
        }
    }
}

pub struct PreviewInit {
    pub manager: CuaPreviewManager,
    pub pipe_path: String,
}

pub fn init(app: AppHandle) -> PreviewInit {
    let manager = CuaPreviewManager::new(app);
    let suffix = uuid::Uuid::new_v4().simple().to_string();
    #[cfg(windows)]
    let pipe_path = format!(
        r"\\.\pipe\xgrass-cua-preview-{}-{}",
        std::process::id(),
        &suffix[..12]
    );
    #[cfg(unix)]
    let pipe_path = std::env::temp_dir()
        .join(format!(
            "xgrass-cua-preview-{}-{}.sock",
            std::process::id(),
            &suffix[..12]
        ))
        .to_string_lossy()
        .to_string();
    #[cfg(not(any(windows, unix)))]
    let pipe_path = String::new();
    let server_manager = manager.clone();
    let path = pipe_path.clone();
    tauri::async_runtime::spawn(async move {
        serve_pipe(server_manager, path).await;
    });
    let gc_manager = manager.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            gc_manager.gc().await;
        }
    });
    let restart_manager = manager.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(50)).await;
            restart_manager.drain_restarts().await;
            restart_manager.reclaim_host_foreground().await;
        }
    });
    PreviewInit { manager, pipe_path }
}

#[cfg(windows)]
async fn serve_pipe(manager: CuaPreviewManager, path: String) {
    use tokio::net::windows::named_pipe::ServerOptions;
    let mut first = true;
    loop {
        let server = loop {
            match ServerOptions::new()
                .first_pipe_instance(first)
                .create(&path)
            {
                Ok(server) => break server,
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
        };
        first = false;
        if server.connect().await.is_err() {
            continue;
        }
        manager.reset_session().await;
        let (reader, _writer) = tokio::io::split(server);
        let mut lines = BufReader::new(reader).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(value) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            manager.handle_event(value).await;
        }
        manager.reset_session().await;
    }
}

#[cfg(unix)]
async fn serve_pipe(manager: CuaPreviewManager, path: String) {
    use tokio::net::UnixListener;
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(_) => return,
    };
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            continue;
        };
        manager.reset_session().await;
        let (reader, _writer) = stream.into_split();
        let mut lines = BufReader::new(reader).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(value) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            manager.handle_event(value).await;
        }
        manager.reset_session().await;
    }
}

#[cfg(not(any(windows, unix)))]
async fn serve_pipe(_manager: CuaPreviewManager, _path: String) {}

/// Keep xgrass above CUA targets. `ShowWindow(SW_SHOWNOACTIVATE)` and
/// `AttachThreadInput` raise z-order without changing GetForegroundWindow,
/// so a focus-only reclaim never sees the jump.
#[cfg(windows)]
fn keep_host_above_targets(app: &AppHandle, targets: &[isize]) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetAncestor, GetForegroundWindow, GetWindow, GetWindowThreadProcessId, SetForegroundWindow,
        SetWindowPos, GA_ROOT, GW_HWNDPREV, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    };

    #[link(name = "user32")]
    unsafe extern "system" {
        fn AttachThreadInput(id_attach: u32, id_attach_to: u32, attach: i32) -> i32;
    }

    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let Ok(host_raw) = window.hwnd() else {
        return;
    };
    let host_hwnd = HWND(host_raw.0);
    let host = unsafe { GetAncestor(host_hwnd, GA_ROOT) };
    let host = if host.0.is_null() { host_hwnd } else { host };
    let host_id = host.0 as isize;

    let target_roots: HashSet<isize> = targets
        .iter()
        .copied()
        .map(|id| {
            let hwnd = HWND(id as *mut _);
            let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
            if root.0.is_null() {
                id
            } else {
                root.0 as isize
            }
        })
        .filter(|id| *id != 0 && *id != host_id)
        .collect();
    if target_roots.is_empty() {
        return;
    }

    let covers = unsafe {
        let mut current = host;
        let mut found = false;
        loop {
            let hwnd = match GetWindow(current, GW_HWNDPREV) {
                Ok(next) if !next.0.is_null() => next,
                _ => break,
            };
            let root = GetAncestor(hwnd, GA_ROOT);
            let id = if root.0.is_null() {
                hwnd.0 as isize
            } else {
                root.0 as isize
            };
            if target_roots.contains(&id) {
                found = true;
                break;
            }
            current = hwnd;
        }
        found
    };

    let fg = unsafe { GetForegroundWindow() };
    let fg_root = if fg.0.is_null() {
        HWND(std::ptr::null_mut())
    } else {
        unsafe { GetAncestor(fg, GA_ROOT) }
    };
    let fg_id = fg_root.0 as isize;
    let stole_focus = !fg_root.0.is_null() && target_roots.contains(&fg_id);

    if !covers && !stole_focus {
        return;
    }

    let _ = unsafe {
        SetWindowPos(
            host,
            Some(HWND_TOP),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    };

    if stole_focus {
        unsafe {
            let mut host_pid = 0u32;
            let mut fg_pid = 0u32;
            let host_tid = GetWindowThreadProcessId(host, Some(&mut host_pid));
            let fg_tid = GetWindowThreadProcessId(fg_root, Some(&mut fg_pid));
            let this_tid = GetCurrentThreadId();
            let _ = AttachThreadInput(this_tid, fg_tid, 1);
            let _ = AttachThreadInput(this_tid, host_tid, 1);
            let _ = SetForegroundWindow(host);
            let _ = AttachThreadInput(this_tid, fg_tid, 0);
            let _ = AttachThreadInput(this_tid, host_tid, 0);
        }
        let _ = app
            .get_webview_window("main")
            .and_then(|window| window.set_focus().ok());
    }
}

pub fn protocol_response(
    manager: &CuaPreviewManager,
    request: &tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    use tauri::http::{Response, StatusCode};
    let id = request
        .uri()
        .path()
        .trim_start_matches('/')
        .split('/')
        .next()
        .unwrap_or_default()
        .to_string();
    let frame = if id.is_empty() {
        None
    } else {
        tauri::async_runtime::block_on(manager.frame(&id))
    };
    let (status, content_type, body) = match frame {
        Some(bytes) => (StatusCode::OK, "image/jpeg", bytes.as_ref().clone()),
        None => (StatusCode::NOT_FOUND, "text/plain", b"no frame".to_vec()),
    };
    Response::builder()
        .status(status)
        .header("Content-Type", content_type)
        .header("Cache-Control", "no-store")
        .header("Access-Control-Allow-Origin", "*")
        .body(body)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

#[tauri::command]
pub async fn cua_preview_list(
    manager: State<'_, CuaPreviewManager>,
) -> Result<Vec<PreviewView>, String> {
    Ok(manager.views().await)
}

#[tauri::command]
pub async fn cua_preview_close(
    manager: State<'_, CuaPreviewManager>,
    id: String,
) -> Result<bool, String> {
    Ok(manager.close(&id).await)
}

#[tauri::command]
pub async fn cua_preview_retry(
    manager: State<'_, CuaPreviewManager>,
    id: String,
) -> Result<(), String> {
    manager.retry(&id).await;
    Ok(())
}

#[tauri::command]
pub async fn cua_preview_set_visible(
    manager: State<'_, CuaPreviewManager>,
    id: String,
    visible: bool,
) -> Result<(), String> {
    manager.set_visible(&id, visible).await;
    Ok(())
}

#[tauri::command]
pub async fn cua_preview_set_size(
    manager: State<'_, CuaPreviewManager>,
    id: String,
    max_edge: u32,
) -> Result<(), String> {
    manager.set_max_edge(&id, max_edge).await;
    Ok(())
}
