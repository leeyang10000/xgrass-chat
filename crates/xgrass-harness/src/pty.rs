//! Persistent PTYs: user-owned Terminal app sessions, worker-owned
//! `app-terminal-pty` MCP sessions, and legacy `terminal_*` sessions.

use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use serde_json::{json, Value};
use tokio::sync::broadcast;

use crate::jobs::{JobCompletion, JobRegistry, JobStatus};
use crate::llm::ToolSchema;
use crate::session::now_ms;
use crate::tool::{DynamicTools, Tool, ToolContext, ToolOutcome};
use xgrass_sandbox::{CommandSpec, Sandbox};

/// Public metadata for one live app-bound PTY session.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PtySessionInfo {
    pub id: String,
    /// `user` or `worker`.
    pub owner: String,
    pub name: String,
    pub alive: bool,
    pub total_lines: usize,
}

const MAX_OUTPUT_BYTES: usize = 256 * 1024;
const DEFAULT_COLS: u16 = 160;
const DEFAULT_ROWS: u16 = 40;
const STARTUP_SILENCE_MS: u64 = 300;
const IDLE_SILENCE_MS: u64 = 3000;
const PROBE_INTERVAL_MS: u64 = 50;
const DEFAULT_TIMEOUT_MS: u64 = 30_000;
const DEFAULT_READ_LINES: usize = 500;

/// One raw PTY event forwarded to the UI's terminal emulator.
#[derive(Clone, Debug)]
pub struct TerminalEvent {
    pub session_id: String,
    /// `data`, `exit` or `title`.
    pub event: String,
    pub data: Value,
}

/// Sink that turns PTY activity into the shell's `ChatEvent::Terminal`.
pub type TerminalEventSink = Arc<dyn Fn(TerminalEvent) + Send + Sync>;

/// Terminal output paging result.
#[derive(Clone, Debug)]
pub struct TerminalPage {
    pub text: String,
    pub total_lines: usize,
    pub line_begin: usize,
    pub line_end: usize,
    pub truncated: bool,
}

struct TerminalOutput {
    lines: std::collections::VecDeque<String>,
    partial: String,
    dropped: usize,
    bytes: usize,
    last_write_ms: AtomicI64,
}

impl TerminalOutput {
    fn new() -> Self {
        Self {
            lines: std::collections::VecDeque::new(),
            partial: String::new(),
            dropped: 0,
            bytes: 0,
            last_write_ms: AtomicI64::new(now_ms()),
        }
    }

    fn append(&mut self, text: &str) {
        self.last_write_ms.store(now_ms(), Ordering::SeqCst);
        let normalized = text.replace("\r\n", "\n");
        let mut rest = normalized.as_str();
        while let Some(index) = rest.find('\n') {
            let mut line = &rest[..index];
            if let Some(last) = line.rsplit('\r').next() {
                if line.contains('\r') {
                    line = last;
                }
            }
            self.push_line(line.to_string());
            rest = &rest[index + 1..];
        }
        if !rest.is_empty() {
            if let Some(index) = rest.rfind('\r') {
                self.partial.clear();
                self.partial.push_str(&rest[index + 1..]);
            } else {
                self.partial.push_str(rest);
            }
        }
    }

    fn push_line(&mut self, line: String) {
        self.bytes += line.len() + 1;
        self.lines.push_back(line);
        while self.bytes > MAX_OUTPUT_BYTES {
            let Some(front) = self.lines.pop_front() else {
                break;
            };
            self.bytes = self.bytes.saturating_sub(front.len() + 1);
            self.dropped += 1;
        }
    }

    fn total_lines(&self) -> usize {
        self.dropped + self.lines.len() + usize::from(!self.partial.is_empty())
    }

    fn read(&self, offset: usize, count: usize) -> TerminalPage {
        let total = self.total_lines();
        let end = total.saturating_sub(offset);
        let begin = end.saturating_sub(count.max(1));
        let truncated = begin < self.dropped;
        let mut lines = Vec::new();
        for index in begin..end {
            if index < self.dropped {
                continue;
            }
            let local = index - self.dropped;
            if local < self.lines.len() {
                lines.push(self.lines[local].clone());
            } else if local == self.lines.len() && !self.partial.is_empty() {
                lines.push(self.partial.clone());
            }
        }
        TerminalPage {
            text: lines.join("\n"),
            total_lines: total,
            line_begin: begin,
            line_end: end,
            truncated,
        }
    }

    /// Read an absolute 1-based inclusive line range over the retained output.
    /// Out-of-range values are clamped.
    fn read_range(&self, from_line: usize, to_line: usize) -> TerminalPage {
        let total = self.total_lines();
        if total == 0 {
            return TerminalPage {
                text: String::new(),
                total_lines: 0,
                line_begin: 0,
                line_end: 0,
                truncated: false,
            };
        }
        let from = from_line.max(1).min(total);
        let to = to_line.max(from).min(total);
        let begin = from - 1;
        let end = to;
        let truncated = begin < self.dropped;
        let mut lines = Vec::new();
        for index in begin..end {
            if index < self.dropped {
                continue;
            }
            let local = index - self.dropped;
            if local < self.lines.len() {
                lines.push(self.lines[local].clone());
            } else if local == self.lines.len() && !self.partial.is_empty() {
                lines.push(self.partial.clone());
            }
        }
        TerminalPage {
            text: lines.join("\n"),
            total_lines: total,
            line_begin: begin,
            line_end: end,
            truncated,
        }
    }

    fn tail(&self, count: usize) -> String {
        self.read(0, count).text
    }

    fn last_write_ms(&self) -> i64 {
        self.last_write_ms.load(Ordering::SeqCst)
    }
}

/// Raw byte ring feeding the UI terminal emulator. The line buffer above stays
/// authoritative for `terminal_read` and the model; this copy keeps escape
/// sequences and cursor movement intact so xterm can replay a screen.
struct RawOutput {
    bytes: VecDeque<u8>,
    dropped: bool,
}

impl RawOutput {
    fn new() -> Self {
        Self {
            bytes: VecDeque::new(),
            dropped: false,
        }
    }

    fn append(&mut self, bytes: &[u8]) {
        self.bytes.extend(bytes.iter().copied());
        while self.bytes.len() > MAX_OUTPUT_BYTES {
            self.bytes.pop_front();
            self.dropped = true;
        }
    }

    /// Decoded approximate history; `true` when the front was truncated.
    fn snapshot(&self) -> (String, bool) {
        let bytes: Vec<u8> = self.bytes.iter().copied().collect();
        (String::from_utf8_lossy(&bytes).into_owned(), self.dropped)
    }
}

/// Ownership boundary: UI-attached user terminals are never visible to worker
/// tools; worker terminals created through the Terminal app MCP are scoped to
/// the app instance; legacy `terminal_*` sessions have `app_key: None`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PtyOwner {
    User { app_key: String, session_id: String },
    Worker { app_key: Option<String> },
}

impl PtyOwner {
    pub fn is_user(&self) -> bool {
        matches!(self, Self::User { .. })
    }

    pub fn app_key(&self) -> Option<&str> {
        match self {
            Self::User { app_key, .. } => Some(app_key),
            Self::Worker { app_key } => app_key.as_deref(),
        }
    }

    pub fn user_session_id(&self) -> Option<&str> {
        match self {
            Self::User { session_id, .. } => Some(session_id),
            Self::Worker { .. } => None,
        }
    }

    fn is_mcp_worker_for(&self, app_key: &str) -> bool {
        matches!(self, Self::Worker { app_key: Some(owner) } if owner == app_key)
    }

    fn is_user_slot(&self, app_key: &str, session_id: &str) -> bool {
        matches!(
            self,
            Self::User {
                app_key: owner,
                session_id: slot,
            } if owner == app_key && slot == session_id
        )
    }
}

/// One raw byte-stream event for the user Terminal WebSocket.
#[derive(Clone, Debug)]
pub enum RawOutputEvent {
    Data(Vec<u8>),
    Exit,
}

/// One persistent terminal.
pub struct PtySession {
    id: String,
    title: String,
    kind: String,
    cwd: PathBuf,
    created_at: i64,
    owner: PtyOwner,
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn std::io::Write + Send>>,
    child: Mutex<Box<dyn Child + Send + Sync>>,
    output: Mutex<TerminalOutput>,
    raw: Mutex<RawOutput>,
    raw_tx: broadcast::Sender<RawOutputEvent>,
    events: Option<TerminalEventSink>,
    alive: AtomicBool,
    active_send: AtomicBool,
}

impl PtySession {
    /// Session id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Display title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Start directory.
    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    /// Unix millis when the session was created.
    pub fn created_at(&self) -> i64 {
        self.created_at
    }

    /// Backend type (`shell`).
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// Session ownership boundary.
    pub fn owner(&self) -> &PtyOwner {
        &self.owner
    }

    /// Whether the process is still running.
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// Whether this terminal belongs to the user's Terminal app UI.
    pub fn is_user_owned(&self) -> bool {
        self.owner.is_user()
    }

    /// Approximate buffered line count.
    pub fn total_lines(&self) -> usize {
        self.output.lock().expect("pty output lock").total_lines()
    }

    /// Subscribe to raw output and take a replay snapshot atomically with
    /// respect to the reader's append+send, so no bytes are missed or doubled.
    pub fn subscribe_raw(&self) -> (String, bool, broadcast::Receiver<RawOutputEvent>) {
        let raw = self.raw.lock().expect("pty raw lock");
        let (snapshot, truncated) = raw.snapshot();
        let receiver = self.raw_tx.subscribe();
        (snapshot, truncated, receiver)
    }

    /// Write raw text (no Enter).
    pub fn write_text(&self, text: &str) -> Result<(), String> {
        let mut writer = self.writer.lock().expect("pty writer lock");
        writer
            .write_all(text.as_bytes())
            .map_err(|error| format!("write terminal: {error}"))?;
        writer
            .flush()
            .map_err(|error| format!("flush terminal: {error}"))?;
        Ok(())
    }

    /// Resize the PTY so full-screen programs repaint at the panel's size.
    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        let cols = cols.clamp(2, 500);
        let rows = rows.clamp(1, 500);
        self.master
            .lock()
            .expect("pty master lock")
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| format!("resize terminal: {error}"))
    }

    /// Approximate screen history decoded from the raw byte ring.
    pub fn raw_snapshot(&self) -> Value {
        let (data, truncated) = self.raw.lock().expect("pty raw lock").snapshot();
        json!({ "data": data, "truncated": truncated })
    }

    fn emit(&self, event: &str, data: Value) {
        let Some(sink) = &self.events else {
            return;
        };
        sink(TerminalEvent {
            session_id: self.id.clone(),
            event: event.to_string(),
            data,
        });
    }

    /// Read a page of retained output.
    pub fn read(&self, offset: usize, count: usize) -> TerminalPage {
        self.output
            .lock()
            .expect("pty output lock")
            .read(offset, count)
    }

    /// Read an absolute 1-based inclusive line range.
    pub fn read_range(&self, from_line: usize, to_line: usize) -> TerminalPage {
        self.output
            .lock()
            .expect("pty output lock")
            .read_range(from_line, to_line)
    }

    /// Read the newest `count` lines.
    pub fn tail(&self, count: usize) -> String {
        self.output.lock().expect("pty output lock").tail(count)
    }

    /// Send one text and wait for output silence.
    pub async fn send_and_wait(
        &self,
        text: &str,
        submit: bool,
        timeout: Duration,
    ) -> Result<(String, String), String> {
        if self.is_user_owned() {
            return Err("terminal was taken over by the user; open a new terminal".into());
        }
        if self
            .active_send
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("another terminal_send is active on this session".into());
        }
        let result = self.send_inner(text, submit, timeout).await;
        self.active_send.store(false, Ordering::SeqCst);
        result
    }

    async fn send_inner(
        &self,
        text: &str,
        submit: bool,
        timeout: Duration,
    ) -> Result<(String, String), String> {
        let mut payload = text.to_string();
        if submit {
            payload.push('\r');
        }
        self.write_text(&payload)?;
        let started = Instant::now();
        let mut last_write = self.output.lock().expect("pty output lock").last_write_ms();
        loop {
            if !self.is_alive() {
                return Ok(("session_exit".into(), self.tail(500)));
            }
            if started.elapsed() >= timeout {
                return Ok(("timeout".into(), self.tail(500)));
            }
            tokio::time::sleep(Duration::from_millis(PROBE_INTERVAL_MS)).await;
            let now = now_ms();
            let current = self.output.lock().expect("pty output lock").last_write_ms();
            if current != last_write {
                last_write = current;
            } else if now - last_write >= IDLE_SILENCE_MS as i64 {
                return Ok(("inferred_idle".into(), self.tail(500)));
            }
        }
    }

    /// Send a signal. `SIGKILL` on the shell is rejected.
    pub fn signal(&self, signal: &str) -> Result<(), String> {
        match signal {
            "SIGINT" => self.write_text("\u{3}"),
            "SIGTSTP" => self.write_text("\u{1a}"),
            "SIGKILL" | "SIGTERM" | "SIGHUP" => {
                if signal == "SIGKILL" {
                    return Err("SIGKILL on the shell is rejected; use terminal_close".into());
                }
                let mut child = self.child.lock().expect("pty child lock");
                child.kill().map_err(|error| error.to_string())
            }
            other => Err(format!("unsupported signal {other}")),
        }
    }

    /// Close the terminal and kill its process tree.
    pub fn close(&self) -> Result<&'static str, String> {
        if !self.alive.swap(false, Ordering::SeqCst) {
            return Ok("already-closing");
        }
        let mut child = self.child.lock().expect("pty child lock");
        let _ = child.kill();
        let _ = child.wait();
        Ok("closed")
    }

    fn snapshot(&self) -> Value {
        json!({
            "sessionId": self.id,
            "name": self.title,
            "type": self.kind,
            "cwd": self.cwd.to_string_lossy().replace('\\', "/"),
            "createdAt": self.created_at,
            "alive": self.is_alive(),
            "userOwned": self.is_user_owned(),
        })
    }
}

/// Agent-owned terminal registry.
pub struct PtyManager {
    sessions: Mutex<BTreeMap<String, Arc<PtySession>>>,
    events: Option<TerminalEventSink>,
    /// Standing access mode for agent terminals. `None` (unit tests only) is
    /// unconfined; the runtime always supplies the sandbox it built.
    sandbox: Option<Sandbox>,
}

impl Default for PtyManager {
    fn default() -> Self {
        Self::new()
    }
}

impl PtyManager {
    /// Empty manager.
    pub fn new() -> Self {
        Self {
            sessions: Mutex::new(BTreeMap::new()),
            events: None,
            sandbox: None,
        }
    }

    /// Empty manager that forwards raw output to the shell's event stream.
    pub fn with_events(events: TerminalEventSink) -> Self {
        Self {
            sessions: Mutex::new(BTreeMap::new()),
            events: Some(events),
            sandbox: None,
        }
    }

    /// Confine agent terminals to the standing access mode.
    pub fn with_sandbox(mut self, sandbox: Sandbox) -> Self {
        self.sandbox = Some(sandbox);
        self
    }

    /// Open one persistent legacy agent shell (`terminal_open`).
    pub fn open(
        &self,
        kind: &str,
        name: Option<&str>,
        cwd: &Path,
    ) -> Result<Arc<PtySession>, String> {
        self.open_with_owner(kind, name, cwd, PtyOwner::Worker { app_key: None }, false)
    }

    /// Open one worker-owned shell scoped to the Terminal app MCP.
    pub fn open_worker(
        &self,
        app_key: &str,
        name: Option<&str>,
        cwd: &Path,
    ) -> Result<Arc<PtySession>, String> {
        self.open_with_owner(
            "shell",
            name,
            cwd,
            PtyOwner::Worker {
                app_key: Some(app_key.to_string()),
            },
            false,
        )
    }

    /// Return the live user session for one `(app_key, session_id)` slot,
    /// creating it on first attach. User sessions are unconfined and use the
    /// user's preferred shell; different session ids stay independent.
    pub fn get_or_create_user(
        &self,
        app_key: &str,
        session_id: &str,
        cwd: &Path,
    ) -> Result<Arc<PtySession>, String> {
        if session_id.trim().is_empty() {
            return Err("user terminal session id must not be empty".into());
        }
        {
            let mut sessions = self.sessions.lock().expect("pty sessions lock");
            let existing = sessions
                .values()
                .find(|session| {
                    session.owner.is_user_slot(app_key, session_id) && session.is_alive()
                })
                .cloned();
            if let Some(session) = existing {
                return Ok(session);
            }
            sessions.retain(|_, session| {
                !(session.owner.is_user_slot(app_key, session_id) && !session.is_alive())
            });
        }
        self.open_with_owner(
            "shell",
            Some("user"),
            cwd,
            PtyOwner::User {
                app_key: app_key.to_string(),
                session_id: session_id.to_string(),
            },
            true,
        )
    }

    /// Live user session slots for one app, ordered by creation time.
    pub fn list_user_sessions(&self, app_key: &str) -> Vec<String> {
        let sessions = self.sessions.lock().expect("pty sessions lock");
        let mut matching: Vec<(i64, String)> = sessions
            .values()
            .filter(|session| {
                matches!(
                    &session.owner,
                    PtyOwner::User {
                        app_key: owner,
                        ..
                    } if owner == app_key
                ) && session.is_alive()
            })
            .filter_map(|session| {
                session
                    .owner
                    .user_session_id()
                    .map(|session_id| (session.created_at, session_id.to_string()))
            })
            .collect();
        matching.sort();
        matching.into_iter().map(|(_, id)| id).collect()
    }

    /// Close one user session slot without touching other sessions.
    pub fn close_user_session(&self, app_key: &str, session_id: &str) -> bool {
        let removed: Vec<Arc<PtySession>> = {
            let mut map = self.sessions.lock().expect("pty sessions lock");
            let keys: Vec<String> = map
                .iter()
                .filter(|(_, session)| session.owner.is_user_slot(app_key, session_id))
                .map(|(id, _)| id.clone())
                .collect();
            keys.into_iter().filter_map(|id| map.remove(&id)).collect()
        };
        if removed.is_empty() {
            return false;
        }
        for session in removed {
            let _ = session.close();
        }
        true
    }

    /// Look up an existing user slot bound to this app without creating one.
    pub fn find_user_session(&self, app_key: &str, session_id: &str) -> Option<Arc<PtySession>> {
        self.sessions
            .lock()
            .expect("pty sessions lock")
            .values()
            .find(|session| session.owner.is_user_slot(app_key, session_id))
            .cloned()
    }

    /// Look up an existing worker session owned by this app's MCP provider.
    /// Legacy `app_key: None` sessions and other apps never match.
    pub fn find_worker_session(&self, app_key: &str, session_id: &str) -> Option<Arc<PtySession>> {
        self.sessions
            .lock()
            .expect("pty sessions lock")
            .get(session_id)
            .filter(|session| session.owner.is_mcp_worker_for(app_key))
            .cloned()
    }

    /// Close one existing session matching owner (`user` or `worker`) and the
    /// app binding. Removes the registry entry so a refresh cannot resurrect it.
    pub fn close_owned_session(&self, app_key: &str, owner: &str, session_id: &str) -> bool {
        let removed: Option<Arc<PtySession>> = {
            let mut map = self.sessions.lock().expect("pty sessions lock");
            let key = map
                .iter()
                .find(|(_, session)| match owner {
                    "user" => session.owner.is_user_slot(app_key, session_id),
                    "worker" => {
                        session.id() == session_id && session.owner.is_mcp_worker_for(app_key)
                    }
                    _ => false,
                })
                .map(|(id, _)| id.clone());
            key.and_then(|id| map.remove(&id))
        };
        let Some(session) = removed else {
            return false;
        };
        let _ = session.close();
        true
    }

    /// Remove one session from the registry and close it. Used by explicit
    /// worker/MCP close so a closed session never reappears after refresh.
    pub fn close_session_registry(&self, session_id: &str) -> Result<&'static str, String> {
        let session = self
            .sessions
            .lock()
            .expect("pty sessions lock")
            .remove(session_id)
            .ok_or_else(|| format!("unknown terminal session {session_id:?}"))?;
        session.close()
    }

    /// Public metadata for every registered user/worker session bound to this
    /// app, ordered by creation time. Used by the Terminal app `view=all` list.
    pub fn list_app_sessions(&self, app_key: &str) -> Vec<PtySessionInfo> {
        let sessions = self.sessions.lock().expect("pty sessions lock");
        let mut matching: Vec<(i64, String, PtySessionInfo)> = sessions
            .values()
            .filter_map(|session| {
                let (owner, id) = match &session.owner {
                    PtyOwner::User {
                        app_key: owner,
                        session_id,
                    } if owner == app_key => ("user", session_id.clone()),
                    PtyOwner::Worker {
                        app_key: Some(owner),
                    } if owner == app_key => ("worker", session.id.clone()),
                    _ => return None,
                };
                let info = PtySessionInfo {
                    id,
                    owner: owner.to_string(),
                    name: session.title.clone(),
                    alive: session.is_alive(),
                    total_lines: session.total_lines(),
                };
                Some((session.created_at, session.id.clone(), info))
            })
            .collect();
        matching.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
        matching.into_iter().map(|(_, _, info)| info).collect()
    }

    fn open_with_owner(
        &self,
        kind: &str,
        name: Option<&str>,
        cwd: &Path,
        owner: PtyOwner,
        user_session: bool,
    ) -> Result<Arc<PtySession>, String> {
        if kind != "shell" {
            return Err(format!("unsupported terminal type {kind:?}; use \"shell\""));
        }
        let mut command_candidates = Vec::new();
        if user_session {
            command_candidates.push(user_shell_command());
            #[cfg(windows)]
            {
                let comspec = std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into());
                if comspec != command_candidates[0].0 {
                    command_candidates.push((comspec, Vec::new()));
                }
            }
        } else {
            command_candidates.push(self.confined_shell_command(cwd)?);
        }
        let mut last_error = None;
        for (program, args) in command_candidates {
            match spawn_pty_process(&program, &args, cwd) {
                Ok(spawned) => {
                    let id = format!("term-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
                    let (raw_tx, _) = broadcast::channel(512);
                    let session = Arc::new(PtySession {
                        id,
                        title: name.unwrap_or("shell").to_string(),
                        kind: kind.to_string(),
                        cwd: cwd.to_path_buf(),
                        created_at: now_ms(),
                        owner: owner.clone(),
                        master: Mutex::new(spawned.master),
                        writer: Mutex::new(spawned.writer),
                        child: Mutex::new(spawned.child),
                        output: Mutex::new(TerminalOutput::new()),
                        raw: Mutex::new(RawOutput::new()),
                        raw_tx,
                        events: self.events.clone(),
                        alive: AtomicBool::new(true),
                        active_send: AtomicBool::new(false),
                    });
                    spawn_reader(session.clone(), spawned.reader);
                    self.sessions
                        .lock()
                        .expect("pty sessions lock")
                        .insert(session.id.clone(), session.clone());
                    return Ok(session);
                }
                Err(error) => last_error = Some(error),
            }
        }
        Err(last_error.unwrap_or_else(|| "spawn PTY shell failed".into()))
    }

    /// The argv the PTY child runs. A confined sandbox wraps the interactive
    /// shell in the same runner bash uses; a missing runner is a hard error so
    /// a confined terminal never falls back to unconfined.
    fn confined_shell_command(&self, cwd: &Path) -> Result<(String, Vec<String>), String> {
        let (program, args) = shell_command();
        let Some(sandbox) = self
            .sandbox
            .as_ref()
            .filter(|sandbox| sandbox.is_confined())
        else {
            return Ok((program, args));
        };
        let spec = CommandSpec {
            program: PathBuf::from(&program),
            args,
            cwd: cwd.to_path_buf(),
            env: Default::default(),
            inherit_env: true,
            msys: false,
        };
        match sandbox.confine(&spec).map_err(|error| error.message)? {
            (program, args) => Ok((program.to_string_lossy().into_owned(), args)),
        }
    }

    /// Find one session.
    pub fn get(&self, id: &str) -> Option<Arc<PtySession>> {
        self.sessions
            .lock()
            .expect("pty sessions lock")
            .get(id)
            .cloned()
    }

    /// Every session.
    pub fn list(&self) -> Vec<Arc<PtySession>> {
        self.sessions
            .lock()
            .expect("pty sessions lock")
            .values()
            .cloned()
            .collect()
    }

    /// Worker/agent sessions only; user Terminal sessions are never listed.
    pub fn list_agent_sessions(&self) -> Vec<Arc<PtySession>> {
        self.list()
            .into_iter()
            .filter(|session| !session.is_user_owned())
            .collect()
    }

    /// Worker sessions created through one Terminal app MCP instance.
    pub fn list_worker_sessions(&self, app_key: &str) -> Vec<Arc<PtySession>> {
        self.list()
            .into_iter()
            .filter(|session| session.owner.is_mcp_worker_for(app_key))
            .collect()
    }

    /// Close every user and worker session tied to one app key.
    pub fn close_sessions_for_app(&self, app_key: &str) {
        let sessions: Vec<Arc<PtySession>> = {
            let mut map = self.sessions.lock().expect("pty sessions lock");
            let keys: Vec<String> = map
                .iter()
                .filter(|(_, session)| session.owner.app_key() == Some(app_key))
                .map(|(id, _)| id.clone())
                .collect();
            keys.into_iter().filter_map(|id| map.remove(&id)).collect()
        };
        for session in sessions {
            let _ = session.close();
        }
    }

    /// Close every session.
    pub fn shutdown(&self) {
        let sessions: Vec<Arc<PtySession>> = {
            let mut map = self.sessions.lock().expect("pty sessions lock");
            std::mem::take(&mut *map).into_values().collect()
        };
        for session in sessions {
            let _ = session.close();
        }
    }
}

struct SpawnedPty {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
    reader: Box<dyn Read + Send>,
}

fn spawn_pty_process(program: &str, args: &[String], cwd: &Path) -> Result<SpawnedPty, String> {
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: DEFAULT_ROWS,
            cols: DEFAULT_COLS,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|error| format!("open PTY: {error}"))?;
    let mut command = CommandBuilder::new(program);
    for arg in args {
        command.arg(arg);
    }
    command.cwd(cwd);
    command.env("PAGER", "cat");
    command.env("GIT_PAGER", "cat");
    command.env("TERM", "xterm-256color");
    let child = pair
        .slave
        .spawn_command(command)
        .map_err(|error| format!("spawn PTY shell: {error}"))?;
    drop(pair.slave);
    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|error| format!("PTY reader: {error}"))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|error| format!("PTY writer: {error}"))?;
    Ok(SpawnedPty {
        master: pair.master,
        writer,
        child,
        reader,
    })
}

fn spawn_reader(session: Arc<PtySession>, mut reader: Box<dyn Read + Send>) {
    std::thread::spawn(move || {
        let mut decoder = xgrass_sandbox::output_decode::StreamDecoder::new();
        let mut buffer = [0u8; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let bytes = buffer[..n].to_vec();
                    {
                        let mut raw = session.raw.lock().expect("pty raw lock");
                        raw.append(&bytes);
                        let _ = session.raw_tx.send(RawOutputEvent::Data(bytes));
                    }
                    let text = decoder.push(&buffer[..n]);
                    if !text.is_empty() {
                        session
                            .output
                            .lock()
                            .expect("pty output lock")
                            .append(&text);
                        session.emit("data", json!({ "data": text }));
                    }
                }
            }
        }
        let tail = decoder.finish();
        if !tail.is_empty() {
            session
                .output
                .lock()
                .expect("pty output lock")
                .append(&tail);
            session.emit("data", json!({ "data": tail }));
        }
        session.alive.store(false, Ordering::SeqCst);
        let _ = session.raw_tx.send(RawOutputEvent::Exit);
        session.emit("exit", json!({}));
    });
}

fn shell_command() -> (String, Vec<String>) {
    if cfg!(windows) {
        // ConPTY hosts must answer PSReadLine's cursor queries; cmd.exe is the
        // reliable interactive shell without that protocol exchange.
        let program = std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into());
        (program, Vec::new())
    } else {
        let program = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".into());
        (program, Vec::new())
    }
}

/// User Terminal shell: unconfined and preferring PowerShell on Windows, where
/// xterm.js answers the cursor-position queries PSReadLine emits.
///
/// User tabs skip interactive startup scripts so the prompt appears promptly:
/// `zsh`/`bash`/`fish` get their fast-start flags on Unix, and PowerShell gets
/// `-NoProfile` on Windows. Worker/Agent tabs keep their confined shell.
fn user_shell_command() -> (String, Vec<String>) {
    if cfg!(windows) {
        let program = crate::tools::shell::resolve_pwsh()
            .to_string_lossy()
            .into_owned();
        let args = user_shell_args(&program);
        (program, args)
    } else {
        let program = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".into());
        let args = user_shell_args(&program);
        (program, args)
    }
}

/// Fast-start arguments for a user Terminal shell program.
fn user_shell_args(program: &str) -> Vec<String> {
    let name = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(program)
        .trim_start_matches('-');
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    match stem {
        "pwsh" | "powershell" => vec!["-NoLogo".into(), "-NoProfile".into()],
        "zsh" => vec!["-f".into()],
        "bash" => vec!["--norc".into(), "--noprofile".into()],
        "fish" => vec!["--no-config".into()],
        _ => Vec::new(),
    }
}

/// `terminal_open` tool.
pub struct TerminalOpenTool {
    manager: Arc<PtyManager>,
}

/// `terminal_list` tool.
pub struct TerminalListTool {
    manager: Arc<PtyManager>,
}

/// `terminal_read` tool.
pub struct TerminalReadTool {
    manager: Arc<PtyManager>,
}

/// `terminal_send` tool.
pub struct TerminalSendTool {
    manager: Arc<PtyManager>,
    jobs: Option<Arc<JobRegistry>>,
}

/// `terminal_signal` tool.
pub struct TerminalSignalTool {
    manager: Arc<PtyManager>,
}

/// `terminal_close` tool.
pub struct TerminalCloseTool {
    manager: Arc<PtyManager>,
}

impl TerminalOpenTool {
    pub fn new(manager: Arc<PtyManager>) -> Self {
        Self { manager }
    }
}
impl TerminalListTool {
    pub fn new(manager: Arc<PtyManager>) -> Self {
        Self { manager }
    }
}
impl TerminalReadTool {
    pub fn new(manager: Arc<PtyManager>) -> Self {
        Self { manager }
    }
}
impl TerminalSendTool {
    pub fn new(manager: Arc<PtyManager>, jobs: Option<Arc<JobRegistry>>) -> Self {
        Self { manager, jobs }
    }
}
impl TerminalSignalTool {
    pub fn new(manager: Arc<PtyManager>) -> Self {
        Self { manager }
    }
}
impl TerminalCloseTool {
    pub fn new(manager: Arc<PtyManager>) -> Self {
        Self { manager }
    }
}

fn missing(name: &str, argument: &str) -> ToolOutcome {
    ToolOutcome::failure(name, "INVALID_ARGUMENTS", format!("missing {argument}"))
}

/// Resolve one legacy agent terminal; user Terminal sessions are forbidden.
fn agent_session(
    manager: &Arc<PtyManager>,
    id: &str,
    tool: &str,
) -> Result<Arc<PtySession>, ToolOutcome> {
    let Some(session) = manager.get(id) else {
        return Err(ToolOutcome::failure(
            tool,
            "TERMINAL_NOT_FOUND",
            format!("unknown terminal {id:?}"),
        ));
    };
    if session.is_user_owned() {
        return Err(ToolOutcome::failure(
            tool,
            "TERMINAL_FORBIDDEN",
            format!("terminal {id:?} belongs to the user's Terminal app and is not accessible to worker tools"),
        ));
    }
    Ok(session)
}

/// Resolve one worker MCP terminal scoped to its Terminal app instance.
fn worker_session(
    manager: &Arc<PtyManager>,
    app_key: &str,
    id: &str,
    tool: &str,
) -> Result<Arc<PtySession>, ToolOutcome> {
    let Some(session) = manager.get(id) else {
        return Err(ToolOutcome::failure(
            tool,
            "TERMINAL_NOT_FOUND",
            format!("unknown terminal session {id:?}"),
        ));
    };
    if session.is_user_owned() {
        return Err(ToolOutcome::failure(
            tool,
            "TERMINAL_FORBIDDEN",
            "the requested terminal session belongs to the user and is not accessible to workers",
        ));
    }
    if !session.owner().is_mcp_worker_for(app_key) {
        return Err(ToolOutcome::failure(
            tool,
            "TERMINAL_NOT_FOUND",
            format!("unknown terminal session {id:?}"),
        ));
    }
    Ok(session)
}

#[async_trait]
impl Tool for TerminalOpenTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "terminal_open",
            "Create a persistent, owner-isolated terminal session from a registered backend type. Use this for shell or REPL state that must survive across tool calls.",
            json!({
                "type": "object",
                "properties": {
                    "type": { "type": "string", "description": "Registered terminal backend type, usually \"shell\"." },
                    "name": { "type": "string", "description": "Optional owner-local display name such as \"main\" or \"gdb\"." },
                    "cwd": { "type": "string", "description": "Initial working directory, relative to the Session current directory when not absolute." }
                },
                "required": ["type"]
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(kind) = args.get("type").and_then(Value::as_str) else {
            return missing("terminal_open", "type");
        };
        let cwd = args
            .get("cwd")
            .and_then(Value::as_str)
            .map(|cwd| ctx.host.absolute_path(cwd))
            .unwrap_or_else(|| ctx.cwd.clone());
        match self
            .manager
            .open(kind, args.get("name").and_then(Value::as_str), &cwd)
        {
            Ok(session) => {
                tokio::time::sleep(Duration::from_millis(STARTUP_SILENCE_MS)).await;
                ToolOutcome::success(
                    serde_json::to_string_pretty(&json!({
                        "sessionId": session.id(),
                        "name": session.title(),
                        "cwd": session.cwd().to_string_lossy().replace('\\', "/"),
                        "output": session.tail(100),
                    }))
                    .unwrap_or_default(),
                )
            }
            Err(message) => ToolOutcome::failure("terminal_open", "TERMINAL_FAILED", message),
        }
    }
}

#[async_trait]
impl Tool for TerminalListTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "terminal_list",
            "List persistent terminal sessions owned by the current agent.",
            json!({ "type": "object", "properties": {} }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
        let sessions: Vec<Value> = self
            .manager
            .list_agent_sessions()
            .iter()
            .map(|session| session.snapshot())
            .collect();
        ToolOutcome::success(
            serde_json::to_string_pretty(&json!({ "sessions": sessions })).unwrap_or_default(),
        )
    }
}

#[async_trait]
impl Tool for TerminalReadTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "terminal_read",
            "Read a bounded page of retained output from a persistent terminal without sending input.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": { "type": "string", "description": "Terminal session id." },
                    "offset": { "type": "number", "description": "Newest-relative line offset (default 0)." },
                    "count": { "type": "number", "description": "Requested line count (default 500; backend caps apply)." }
                },
                "required": ["sessionId"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(id) = args.get("sessionId").and_then(Value::as_str) else {
            return missing("terminal_read", "sessionId");
        };
        let session = match agent_session(&self.manager, id, "terminal_read") {
            Ok(session) => session,
            Err(outcome) => return outcome,
        };
        let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let count = args
            .get("count")
            .and_then(Value::as_u64)
            .unwrap_or(DEFAULT_READ_LINES as u64) as usize;
        let page = session.read(offset, count);
        ToolOutcome::success(
            serde_json::to_string_pretty(&json!({
                "text": page.text,
                "totalLines": page.total_lines,
                "lineBegin": page.line_begin,
                "lineEnd": page.line_end,
                "truncated": page.truncated,
            }))
            .unwrap_or_default(),
        )
    }
}

#[async_trait]
impl Tool for TerminalSendTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "terminal_send",
            "Send text to a persistent terminal. By default Enter is submitted and the call waits for a prompt, stdin wait, output silence, timeout, or session exit. Background mode returns a job id for job_output/job_kill.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": { "type": "string", "description": "Terminal session id returned by terminal_open or terminal_list." },
                    "text": { "type": "string", "description": "UTF-8 text to write to the terminal." },
                    "submit": { "type": "boolean", "description": "Submit Enter after text (default true). Set false for control characters or incomplete REPL input." },
                    "run_in_background": { "type": "boolean", "description": "Return a job id immediately; collect with job_output or stop with job_kill." }
                },
                "required": ["sessionId", "text"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(id) = args.get("sessionId").and_then(Value::as_str) else {
            return missing("terminal_send", "sessionId");
        };
        let Some(text) = args.get("text").and_then(Value::as_str) else {
            return missing("terminal_send", "text");
        };
        let session = match agent_session(&self.manager, id, "terminal_send") {
            Ok(session) => session,
            Err(outcome) => return outcome,
        };
        let submit = args.get("submit").and_then(Value::as_bool).unwrap_or(true);
        if args
            .get("run_in_background")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            let Some(jobs) = &self.jobs else {
                return ToolOutcome::failure(
                    "terminal_send",
                    "JOBS_UNAVAILABLE",
                    "background jobs are not available in this build",
                );
            };
            let text = text.to_string();
            let job = jobs.start(
                "pty-send",
                &format!("send to {}", session.title()),
                move |job| {
                    let session = session.clone();
                    let job_out = job.clone();
                    async move {
                        match session
                            .send_and_wait(&text, submit, Duration::from_millis(DEFAULT_TIMEOUT_MS))
                            .await
                        {
                            Ok((reason, output)) => {
                                job_out.append_output(&format!("[{reason}]\n{output}"));
                                JobCompletion {
                                    status: JobStatus::Completed,
                                    cause: crate::jobs::JobCause::Producer,
                                    exit_code: None,
                                    output_tail: String::new(),
                                }
                            }
                            Err(message) => JobCompletion::failed(message),
                        }
                    }
                },
            );
            return ToolOutcome::success(
                serde_json::to_string_pretty(&json!({ "kind": "background", "jobId": job.id() }))
                    .unwrap_or_default(),
            );
        }
        match session
            .send_and_wait(text, submit, Duration::from_millis(DEFAULT_TIMEOUT_MS))
            .await
        {
            Ok((reason, output)) => ToolOutcome::success(
                serde_json::to_string_pretty(&json!({
                    "reason": reason,
                    "output": output,
                }))
                .unwrap_or_default(),
            ),
            Err(message) => ToolOutcome::failure("terminal_send", "TERMINAL_FAILED", message),
        }
    }
}

#[async_trait]
impl Tool for TerminalSignalTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "terminal_signal",
            "Send an allowed signal to the current foreground process group of a persistent terminal.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": { "type": "string", "description": "Terminal session id." },
                    "signal": { "type": "string", "description": "Signal to deliver. Shell-targeted SIGKILL is rejected; use terminal_close.", "enum": ["SIGINT", "SIGTERM", "SIGKILL", "SIGTSTP", "SIGHUP"] }
                },
                "required": ["sessionId", "signal"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(id) = args.get("sessionId").and_then(Value::as_str) else {
            return missing("terminal_signal", "sessionId");
        };
        let Some(signal) = args.get("signal").and_then(Value::as_str) else {
            return missing("terminal_signal", "signal");
        };
        let session = match agent_session(&self.manager, id, "terminal_signal") {
            Ok(session) => session,
            Err(outcome) => return outcome,
        };
        match session.signal(signal) {
            Ok(()) => ToolOutcome::success(json!({ "accepted": true }).to_string()),
            Err(message) => ToolOutcome::failure("terminal_signal", "TERMINAL_FAILED", message),
        }
    }
}

#[async_trait]
impl Tool for TerminalCloseTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "terminal_close",
            "Close one persistent terminal and wait until its captured owned process tree is gone.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": { "type": "string", "description": "Terminal session id." }
                },
                "required": ["sessionId"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(id) = args.get("sessionId").and_then(Value::as_str) else {
            return missing("terminal_close", "sessionId");
        };
        if let Err(outcome) = agent_session(&self.manager, id, "terminal_close") {
            return outcome;
        }
        match self.manager.close_session_registry(id) {
            Ok(status) => ToolOutcome::success(json!({ "status": status }).to_string()),
            Err(message) => ToolOutcome::failure("terminal_close", "TERMINAL_FAILED", message),
        }
    }
}

/// Register the six agent terminal tools.
pub fn register_terminal_tools(
    pipeline: &mut crate::tool::ToolPipeline,
    manager: Arc<PtyManager>,
    jobs: Option<Arc<JobRegistry>>,
) {
    pipeline.register(Arc::new(TerminalOpenTool::new(manager.clone())));
    pipeline.register(Arc::new(TerminalListTool::new(manager.clone())));
    pipeline.register(Arc::new(TerminalReadTool::new(manager.clone())));
    pipeline.register(Arc::new(TerminalSendTool::new(manager.clone(), jobs)));
    pipeline.register(Arc::new(TerminalSignalTool::new(manager.clone())));
    pipeline.register(Arc::new(TerminalCloseTool::new(manager)));
}

/// Raw MCP action names exposed by the Terminal app's in-process `host` MCP
/// server. Full tool names are `mcp__{server}__{action}`.
pub const PTY_MCP_ACTIONS: [&str; 5] = ["create", "list", "read", "write", "close"];

/// Full tool names (`mcp__{server}__action`) for the in-process PTY MCP.
pub fn pty_mcp_tool_names(server: &str) -> Vec<String> {
    PTY_MCP_ACTIONS
        .iter()
        .map(|action| format!("mcp__{server}__{action}"))
        .collect()
}

/// In-process `DynamicTools` provider for a Terminal app's `command: "host"`
/// MCP server. Exposes only worker-owned sessions created through `create`;
/// user Terminal sessions always answer `TERMINAL_FORBIDDEN`.
pub struct PtyMcpProvider {
    manager: Arc<PtyManager>,
    app_key: String,
    server: String,
    cwd: PathBuf,
}

impl PtyMcpProvider {
    pub fn new(
        manager: Arc<PtyManager>,
        app_key: impl Into<String>,
        server: impl Into<String>,
        cwd: impl Into<PathBuf>,
    ) -> Self {
        Self {
            manager,
            app_key: app_key.into(),
            server: server.into(),
            cwd: cwd.into(),
        }
    }

    pub fn tool_names(&self) -> Vec<String> {
        pty_mcp_tool_names(&self.server)
    }
}

impl DynamicTools for PtyMcpProvider {
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        PTY_MCP_ACTIONS
            .iter()
            .map(|action| {
                Arc::new(PtyMcpTool {
                    manager: self.manager.clone(),
                    app_key: self.app_key.clone(),
                    server: self.server.clone(),
                    cwd: self.cwd.clone(),
                    action,
                }) as Arc<dyn Tool>
            })
            .collect()
    }
}

struct PtyMcpTool {
    manager: Arc<PtyManager>,
    app_key: String,
    server: String,
    cwd: PathBuf,
    action: &'static str,
}

impl PtyMcpTool {
    fn full_name(&self) -> String {
        format!("mcp__{}__{}", self.server, self.action)
    }

    fn session_id<'a>(&self, args: &'a Value) -> Result<&'a str, ToolOutcome> {
        args.get("sessionId")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| missing(&self.full_name(), "sessionId"))
    }

    fn resolve(&self, args: &Value) -> Result<Arc<PtySession>, ToolOutcome> {
        let id = self.session_id(args)?;
        worker_session(&self.manager, &self.app_key, id, &self.full_name())
    }
}

#[async_trait]
impl Tool for PtyMcpTool {
    fn schema(&self) -> ToolSchema {
        let name = self.full_name();
        match self.action {
            "create" => ToolSchema::new(
                name,
                "Create a new persistent worker-owned terminal session for this task. The session starts in the workspace directory. It is isolated from the user's own Terminal tab; use list/read/write/close with the returned sessionId on later calls.",
                json!({
                    "type": "object",
                    "properties": {
                        "name": { "type": "string", "description": "Optional display name for the worker terminal session." }
                    },
                    "additionalProperties": false
                }),
            ),
            "list" => ToolSchema::new(
                name,
                "List worker-created terminal sessions (id, name, alive, cwd, totalLines). User terminal sessions are never listed.",
                json!({
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }),
            ),
            "read" => ToolSchema::new(
                name,
                "Read retained output from a worker-created terminal without sending input. Pass either fromLine/toLine for an absolute 1-based inclusive line range (for example lines 10-40) or offset/count counted back from the newest line (offset 0 is newest). Out-of-range values clamp; output reports text, lineBegin, lineEnd, totalLines and truncated.",
                json!({
                    "type": "object",
                    "properties": {
                        "sessionId": { "type": "string", "description": "Worker terminal session id." },
                        "fromLine": { "type": "integer", "minimum": 1, "description": "First line to read, 1-based inclusive." },
                        "toLine": { "type": "integer", "minimum": 1, "description": "Last line to read, 1-based inclusive." },
                        "offset": { "type": "integer", "minimum": 0, "description": "Newest-relative line offset (default 0)." },
                        "count": { "type": "integer", "minimum": 1, "description": "Number of lines from the tail (default 500)." }
                    },
                    "required": ["sessionId"],
                    "additionalProperties": false
                }),
            ),
            "write" => ToolSchema::new(
                name,
                "Write text to a worker-created terminal. Enter is submitted by default; set submit=false for control characters or incomplete input.",
                json!({
                    "type": "object",
                    "properties": {
                        "sessionId": { "type": "string", "description": "Worker terminal session id." },
                        "text": { "type": "string", "description": "UTF-8 text to write." },
                        "submit": { "type": "boolean", "description": "Append Enter after text (default true)." }
                    },
                    "required": ["sessionId", "text"],
                    "additionalProperties": false
                }),
            ),
            "close" => ToolSchema::new(
                name,
                "Close one worker-created terminal session and kill its process tree.",
                json!({
                    "type": "object",
                    "properties": {
                        "sessionId": { "type": "string", "description": "Worker terminal session id." }
                    },
                    "required": ["sessionId"],
                    "additionalProperties": false
                }),
            ),
            _ => ToolSchema::new(name, "Unknown terminal action", json!({ "type": "object" })),
        }
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let name = self.full_name();
        match self.action {
            "create" => {
                let title = args.get("name").and_then(Value::as_str);
                match self.manager.open_worker(&self.app_key, title, &self.cwd) {
                    Ok(session) => ToolOutcome::success(
                        serde_json::to_string_pretty(&json!({
                            "sessionId": session.id(),
                            "name": session.title(),
                            "alive": session.is_alive(),
                            "cwd": session.cwd().to_string_lossy().replace('\\', "/"),
                            "createdAt": session.created_at,
                        }))
                        .unwrap_or_default(),
                    ),
                    Err(message) => ToolOutcome::failure(&name, "TERMINAL_FAILED", message),
                }
            }
            "list" => {
                let sessions: Vec<Value> = self
                    .manager
                    .list_worker_sessions(&self.app_key)
                    .iter()
                    .map(|session| {
                        json!({
                            "sessionId": session.id(),
                            "name": session.title(),
                            "alive": session.is_alive(),
                            "cwd": session.cwd().to_string_lossy().replace('\\', "/"),
                            "totalLines": session.total_lines(),
                            "exitCode": Value::Null,
                        })
                    })
                    .collect();
                ToolOutcome::success(
                    serde_json::to_string_pretty(&json!({ "sessions": sessions }))
                        .unwrap_or_default(),
                )
            }
            "read" => {
                let session = match self.resolve(&args) {
                    Ok(session) => session,
                    Err(outcome) => return outcome,
                };
                let from_line = args
                    .get("fromLine")
                    .and_then(Value::as_u64)
                    .map(|value| value as usize);
                let to_line = args
                    .get("toLine")
                    .and_then(Value::as_u64)
                    .map(|value| value as usize);
                let page = if from_line.is_some() || to_line.is_some() {
                    session.read_range(from_line.unwrap_or(1), to_line.unwrap_or(usize::MAX))
                } else {
                    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
                    let count = args
                        .get("count")
                        .and_then(Value::as_u64)
                        .map(|value| value.clamp(1, 2000) as usize)
                        .unwrap_or(DEFAULT_READ_LINES);
                    session.read(offset, count)
                };
                ToolOutcome::success(
                    serde_json::to_string_pretty(&json!({
                        "text": page.text,
                        "lineBegin": page.line_begin,
                        "lineEnd": page.line_end,
                        "totalLines": page.total_lines,
                        "truncated": page.truncated,
                    }))
                    .unwrap_or_default(),
                )
            }
            "write" => {
                let session = match self.resolve(&args) {
                    Ok(session) => session,
                    Err(outcome) => return outcome,
                };
                let Some(text) = args.get("text").and_then(Value::as_str) else {
                    return missing(&name, "text");
                };
                let submit = args.get("submit").and_then(Value::as_bool).unwrap_or(true);
                let mut payload = text.to_string();
                if submit {
                    payload.push('\r');
                }
                match session.write_text(&payload) {
                    Ok(()) => {
                        ToolOutcome::success(json!({ "ok": true, "submitted": submit }).to_string())
                    }
                    Err(message) => ToolOutcome::failure(&name, "TERMINAL_FAILED", message),
                }
            }
            "close" => {
                let session = match self.resolve(&args) {
                    Ok(session) => session,
                    Err(outcome) => return outcome,
                };
                match self.manager.close_session_registry(session.id()) {
                    Ok(status) => ToolOutcome::success(json!({ "status": status }).to_string()),
                    Err(message) => ToolOutcome::failure(&name, "TERMINAL_FAILED", message),
                }
            }
            other => ToolOutcome::failure(
                &name,
                "INVALID_ARGUMENTS",
                format!("unknown terminal action {other:?}"),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_pages_are_newest_relative() {
        let mut output = TerminalOutput::new();
        output.append("one\ntwo\nthree\n");
        let page = output.read(0, 2);
        assert_eq!(page.text, "two\nthree");
        assert_eq!(page.line_begin, 1);
        assert_eq!(page.line_end, 3);
        let page = output.read(1, 1);
        assert_eq!(page.text, "two");
    }

    #[test]
    fn line_ranges_read_absolute_1_based_inclusive_and_clamp() {
        let mut output = TerminalOutput::new();
        output.append("one\ntwo\nthree\nfour\nfive\n");
        let page = output.read_range(2, 4);
        assert_eq!(page.text, "two\nthree\nfour");
        assert_eq!(page.line_begin, 1);
        assert_eq!(page.line_end, 4);
        assert_eq!(page.total_lines, 5);
        assert!(!page.truncated);

        // Out-of-range requests clamp to the buffered range.
        let clamped = output.read_range(0, 99);
        assert_eq!(clamped.text, "one\ntwo\nthree\nfour\nfive");
        assert_eq!(clamped.line_begin, 0);
        assert_eq!(clamped.line_end, 5);
        let empty = TerminalOutput::new().read_range(2, 4);
        assert_eq!(empty.text, "");
        assert_eq!(empty.total_lines, 0);
        assert_eq!(empty.line_begin, 0);
        assert_eq!(empty.line_end, 0);
    }

    #[cfg(windows)]
    #[test]
    fn user_shell_args_disable_powershell_profile() {
        let (program, args) = user_shell_command();
        let lower = program.to_ascii_lowercase();
        assert!(
            lower.contains("pwsh") || lower.contains("powershell"),
            "Windows user shell should be PowerShell: {program}"
        );
        assert!(
            args.iter().any(|arg| arg == "-NoProfile"),
            "Windows user shell args should include -NoProfile: {args:?}"
        );
        assert!(
            args.iter().any(|arg| arg == "-NoLogo"),
            "Windows user shell args should include -NoLogo: {args:?}"
        );
        assert_eq!(
            user_shell_args(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"),
            vec!["-NoLogo".to_string(), "-NoProfile".to_string()]
        );
        assert_eq!(
            user_shell_args("pwsh.exe"),
            vec!["-NoLogo".to_string(), "-NoProfile".to_string()]
        );
    }

    #[test]
    fn user_shell_args_skip_unix_startup_files() {
        assert_eq!(user_shell_args("/bin/zsh"), vec!["-f".to_string()]);
        assert_eq!(
            user_shell_args("/usr/local/bin/zsh"),
            vec!["-f".to_string()]
        );
        assert_eq!(user_shell_args("-zsh"), vec!["-f".to_string()]);
        assert_eq!(
            user_shell_args("/bin/bash"),
            vec!["--norc".to_string(), "--noprofile".to_string()]
        );
        assert_eq!(
            user_shell_args("/opt/homebrew/bin/bash"),
            vec!["--norc".to_string(), "--noprofile".to_string()]
        );
        assert_eq!(
            user_shell_args("/usr/bin/fish"),
            vec!["--no-config".to_string()]
        );
        assert!(user_shell_args("/bin/sh").is_empty());
        assert!(user_shell_args("/bin/dash").is_empty());
    }

    #[test]
    fn listed_user_session_id_matches_find_user_session() {
        let manager = PtyManager::new();
        let cwd = std::env::temp_dir();
        let session = manager
            .get_or_create_user("release:terminal", "session-slot-1", &cwd)
            .expect("user session");
        let listed = manager.list_app_sessions("release:terminal");
        let user = listed
            .iter()
            .find(|info| info.owner == "user")
            .expect("user session listed");
        // The published id is the user slot id that WebSocket attach resolves,
        // not the internal term-* process id.
        assert_eq!(user.id, "session-slot-1");
        assert_ne!(user.id, session.id());
        let found = manager
            .find_user_session("release:terminal", &user.id)
            .expect("listed id resolves to the user session");
        assert_eq!(found.id(), session.id());
        assert!(manager
            .find_user_session("release:terminal", session.id())
            .is_none());
        session.close().ok();
        manager.shutdown();
    }

    fn tool_context(cwd: &Path) -> ToolContext {
        ToolContext {
            call_id: "test".into(),
            cwd: cwd.to_path_buf(),
            host: Arc::new(crate::host::StdHostFs::new(cwd)),
            shell: Arc::new(crate::host::StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        }
    }

    fn outcome_text(outcome: &ToolOutcome) -> String {
        outcome
            .content
            .iter()
            .filter_map(crate::llm::ContentBlock::as_text)
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[tokio::test]
    async fn mcp_provider_lists_worker_sessions_protects_user_sessions_and_reads_ranges() {
        let manager = Arc::new(PtyManager::new());
        let cwd = std::env::temp_dir();
        let provider = PtyMcpProvider::new(
            manager.clone(),
            "release:terminal",
            "app-terminal-pty",
            cwd.clone(),
        );
        assert_eq!(
            provider.tool_names(),
            vec![
                "mcp__app-terminal-pty__create",
                "mcp__app-terminal-pty__list",
                "mcp__app-terminal-pty__read",
                "mcp__app-terminal-pty__write",
                "mcp__app-terminal-pty__close",
            ]
        );
        let tools = provider.tools();
        let find = |action: &str| {
            tools
                .iter()
                .find(|tool| tool.schema().name == format!("mcp__app-terminal-pty__{action}"))
                .cloned()
                .unwrap_or_else(|| panic!("missing MCP tool {action}"))
        };
        let create = find("create");
        let list = find("list");
        let read = find("read");
        let write = find("write");
        let close = find("close");
        let ctx = tool_context(&cwd);

        // A user Terminal app session is invisible and forbidden to workers.
        let user = manager
            .get_or_create_user("release:terminal", "user-main", &cwd)
            .expect("user session");
        let user_id = user.id().to_string();
        // A second user tab is an independent slot; both are hidden from workers.
        let second_user = manager
            .get_or_create_user("release:terminal", "user-second", &cwd)
            .expect("second user session");
        assert_ne!(second_user.id(), user.id());
        assert_eq!(
            manager.list_user_sessions("release:terminal"),
            vec!["user-main".to_string(), "user-second".to_string()]
        );
        assert_eq!(
            manager.list_user_sessions("release:other"),
            Vec::<String>::new()
        );
        // Worker MCP cannot resolve a user slot by app session id either.
        for (tool, args) in [
            (read.clone(), json!({ "sessionId": user_id })),
            (
                write.clone(),
                json!({ "sessionId": user_id, "text": "echo nope" }),
            ),
            (close.clone(), json!({ "sessionId": user_id })),
        ] {
            let outcome = tool.execute(&ctx, args).await;
            assert!(outcome.is_error, "{user_id} must be forbidden");
            assert_eq!(outcome.error.unwrap().code, "TERMINAL_FORBIDDEN");
        }
        let listed = list.execute(&ctx, json!({})).await;
        assert!(!outcome_text(&listed).contains(&user_id));
        assert_eq!(
            serde_json::from_str::<Value>(&outcome_text(&listed)).unwrap()["sessions"]
                .as_array()
                .unwrap()
                .len(),
            0
        );

        // Legacy terminal_* tools also refuse user sessions and hide them.
        let legacy_list = TerminalListTool::new(manager.clone())
            .execute(&ctx, json!({}))
            .await;
        assert!(!outcome_text(&legacy_list).contains(&user_id));
        let legacy_read = TerminalReadTool::new(manager.clone())
            .execute(&ctx, json!({ "sessionId": user_id }))
            .await;
        assert_eq!(legacy_read.error.unwrap().code, "TERMINAL_FORBIDDEN");

        // Worker create/list/read/write/close round trip.
        let created = create.execute(&ctx, json!({ "name": "mcp-worker" })).await;
        assert!(!created.is_error, "{}", outcome_text(&created));
        let created_json: Value = serde_json::from_str(&outcome_text(&created)).unwrap();
        let session_id = created_json["sessionId"].as_str().unwrap().to_string();
        assert_ne!(session_id, user_id);

        let listed = list.execute(&ctx, json!({})).await;
        let listed_json: Value = serde_json::from_str(&outcome_text(&listed)).unwrap();
        let sessions = listed_json["sessions"].as_array().unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0]["sessionId"], session_id.as_str());
        assert_eq!(sessions[0]["name"], "mcp-worker");
        assert_eq!(sessions[0]["alive"], true);
        assert!(sessions[0]["totalLines"].as_u64().is_some());

        #[cfg(windows)]
        {
            tokio::time::sleep(Duration::from_millis(1200)).await;
            let session = manager.get(&session_id).expect("worker session");
            // Answer ConPTY's startup cursor query like xterm.js does.
            session.write_text("\u{1b}[1;1R").unwrap();
        }
        #[cfg(not(windows))]
        tokio::time::sleep(Duration::from_millis(300)).await;

        let written = write
            .execute(
                &ctx,
                json!({ "sessionId": session_id, "text": "echo mcp-ok", "submit": true }),
            )
            .await;
        assert!(!written.is_error, "{}", outcome_text(&written));

        let deadline = Instant::now() + Duration::from_secs(15);
        let mut full_text = String::new();
        let mut total_lines = 0usize;
        while Instant::now() < deadline {
            let page = read
                .execute(&ctx, json!({ "sessionId": session_id, "count": 2000 }))
                .await;
            let value: Value = serde_json::from_str(&outcome_text(&page)).unwrap();
            full_text = value["text"].as_str().unwrap_or_default().to_string();
            total_lines = value["totalLines"].as_u64().unwrap_or(0) as usize;
            if full_text.contains("mcp-ok") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(full_text.contains("mcp-ok"), "output={full_text:?}");
        assert!(total_lines >= 2, "output={full_text:?}");

        // fromLine/toLine slices the buffered lines with 1-based inclusive bounds.
        let full_lines: Vec<&str> = full_text.split('\n').collect();
        let last_line = total_lines.min(full_lines.len());
        let range = read
            .execute(
                &ctx,
                json!({ "sessionId": session_id, "fromLine": 2, "toLine": last_line }),
            )
            .await;
        assert!(!range.is_error);
        let range_json: Value = serde_json::from_str(&outcome_text(&range)).unwrap();
        assert_eq!(
            range_json["text"].as_str().unwrap_or_default(),
            full_lines[1..last_line].join("\n")
        );
        assert_eq!(range_json["lineBegin"], 1);
        assert_eq!(range_json["lineEnd"], last_line);
        assert_eq!(range_json["totalLines"], total_lines);

        // Out-of-range values clamp rather than fail.
        let clamped = read
            .execute(
                &ctx,
                json!({ "sessionId": session_id, "fromLine": 1, "toLine": 999999 }),
            )
            .await;
        assert!(!clamped.is_error);
        let clamped_json: Value = serde_json::from_str(&outcome_text(&clamped)).unwrap();
        assert_eq!(clamped_json["lineEnd"], total_lines);

        // Unknown ids are NOT_FOUND and never leak a user session.
        let missing = read
            .execute(&ctx, json!({ "sessionId": "term-missing" }))
            .await;
        assert_eq!(missing.error.unwrap().code, "TERMINAL_NOT_FOUND");

        let closed = close
            .execute(&ctx, json!({ "sessionId": session_id }))
            .await;
        assert!(!closed.is_error, "{}", outcome_text(&closed));
        // Explicit close removes the registry entry so a refresh cannot
        // resurrect the closed session.
        assert!(manager.get(&session_id).is_none());
        assert!(manager
            .list_app_sessions("release:terminal")
            .iter()
            .all(|info| info.id != session_id));

        // Closing one user slot leaves the other alive until app cleanup.
        assert!(manager.close_user_session("release:terminal", "user-main"));
        assert!(!user.is_alive());
        assert!(second_user.is_alive());
        assert!(!manager.close_user_session("release:terminal", "user-main"));
        assert_eq!(
            manager.list_user_sessions("release:terminal"),
            vec!["user-second".to_string()]
        );

        manager.close_sessions_for_app("release:terminal");
        assert!(!second_user.is_alive());
        assert!(manager.get(&session_id).is_none());
        manager.shutdown();
    }

    #[test]
    fn carriage_returns_replace_the_partial_line() {
        let mut output = TerminalOutput::new();
        output.append("progress 10%\rprogress 50%\n");
        let page = output.read(0, 10);
        assert_eq!(page.text, "progress 50%");
    }

    #[test]
    fn the_raw_ring_keeps_escape_sequences_for_xterm() {
        let mut raw = RawOutput::new();
        raw.append(b"\x1b[31mred\x1b[0m");
        let (text, truncated) = raw.snapshot();
        assert_eq!(text, "\x1b[31mred\x1b[0m");
        assert!(!truncated);
    }

    #[tokio::test]
    async fn a_shell_round_trips_through_the_pty() {
        let manager = PtyManager::new();
        let cwd = std::env::temp_dir();
        let session = manager.open("shell", Some("test"), &cwd).unwrap();
        tokio::time::sleep(Duration::from_millis(1200)).await;
        // With no UI emulator attached in this test, answer ConPTY's startup
        // cursor-position query the way xterm.js would in the app.
        #[cfg(windows)]
        session.write_text("\u{1b}[1;1R").unwrap();
        let command = "echo pty-ok";
        let (reason, output) = session
            .send_and_wait(command, true, Duration::from_secs(15))
            .await
            .unwrap();
        assert!(matches!(
            reason.as_str(),
            "inferred_idle" | "timeout" | "session_exit"
        ));
        assert!(output.contains("pty-ok"), "output={output:?}");
        let status = session.close().unwrap();
        assert!(status == "closed" || status == "already-closing");
        manager.shutdown();
    }

    /// A user-writable directory outside the sandbox root and its temp
    /// allowances, so an unconfined write would succeed there.
    #[cfg(unix)]
    fn outside_dir(base: &Path) -> Option<PathBuf> {
        let candidate = base
            .parent()?
            .join(format!("xgrass-pty-outside-{}", uuid::Uuid::new_v4()));
        if std::fs::create_dir_all(&candidate).is_err() {
            return None;
        }
        let temp = xgrass_sandbox::canonical_key(&std::env::temp_dir());
        let key = xgrass_sandbox::canonical_key(&candidate);
        if xgrass_sandbox::is_path_under(&key, &temp) {
            let _ = std::fs::remove_dir_all(&candidate);
            return None;
        }
        Some(candidate)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_workspace_write_pty_writes_inside_and_is_denied_outside() {
        use xgrass_sandbox::{Sandbox, SandboxMode};

        let workspace =
            std::env::temp_dir().join(format!("xgrass-pty-confined-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&workspace).unwrap();
        let sandbox = Sandbox::new(SandboxMode::WorkspaceWrite, &workspace).unwrap();
        let manager = PtyManager::new().with_sandbox(sandbox);
        let session = match manager.open("shell", Some("confined"), &workspace) {
            Ok(session) => session,
            Err(message) => {
                // No runner: the confined terminal must fail closed instead of
                // opening an unconfined shell.
                assert!(
                    message.contains("SANDBOX_UNAVAILABLE"),
                    "unexpected open error: {message}"
                );
                let _ = std::fs::remove_dir_all(&workspace);
                return;
            }
        };
        tokio::time::sleep(Duration::from_millis(1500)).await;

        let (_, output) = session
            .send_and_wait("echo inside > inside.txt", true, Duration::from_secs(15))
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(workspace.join("inside.txt"))
                .unwrap_or_default()
                .trim(),
            "inside",
            "output={output:?}"
        );

        if let Some(outside) = outside_dir(&workspace) {
            let target = outside.join("denied.txt");
            let (_, output) = session
                .send_and_wait(
                    &format!("echo outside > '{}'", target.display()),
                    true,
                    Duration::from_secs(15),
                )
                .await
                .unwrap();
            assert!(
                !target.exists(),
                "write outside the workspace was allowed: output={output:?}"
            );
            let _ = std::fs::remove_dir_all(&outside);
        }

        session.close().ok();
        manager.shutdown();
        let _ = std::fs::remove_dir_all(&workspace);
    }

    #[cfg(unix)]
    #[test]
    fn a_full_access_pty_opens_without_a_runner() {
        use xgrass_sandbox::{Sandbox, SandboxMode};

        let workspace =
            std::env::temp_dir().join(format!("xgrass-pty-full-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&workspace).unwrap();
        let sandbox = Sandbox::new(SandboxMode::DangerFullAccess, &workspace).unwrap();
        let manager = PtyManager::new().with_sandbox(sandbox);
        let session = manager
            .open("shell", Some("full"), &workspace)
            .expect("full-access PTY should open");
        assert!(session.is_alive());
        session.close().ok();
        manager.shutdown();
        let _ = std::fs::remove_dir_all(&workspace);
    }
}
