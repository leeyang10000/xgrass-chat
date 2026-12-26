//! Append-only JSONL session log, format version 4, zstd compressed.
//!
//! Layout and naming mirror DeepSeek Harness
//! `packages/session/session-persistence-jsonl`:
//! `<root>/--<normalized-cwd>--/<encoded-id>/session.v4.jsonl.zstd`, with a
//! `session.lock` lease beside the log. Each append is one checksummed zstd
//! frame, so a torn final frame never hides the records before it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Current logical session format version.
pub const SESSION_FORMAT_VERSION: u32 = 4;
/// Lease filename inside a session directory.
pub const LEASE_FILENAME: &str = "session.lock";

const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

/// Physical encoding of a session artifact.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Compression {
    /// Concatenated zstd frames (the default).
    #[default]
    Zstd,
    /// Plain JSONL, useful for tests and debugging.
    None,
}

impl Compression {
    fn suffix(self) -> &'static str {
        match self {
            Self::Zstd => ".zstd",
            Self::None => "",
        }
    }
}

/// Log filename for one format generation.
pub fn session_format_log_filename(version: u32) -> String {
    if version == 0 {
        "session.jsonl".to_string()
    } else {
        format!("session.v{version}.jsonl")
    }
}

/// Configured root and compression for the session store.
#[derive(Clone, Debug)]
pub struct SessionStoreConfig {
    /// Root directory, normally `$XGRASS_HOME/sessions`.
    pub root: PathBuf,
    /// Physical encoding for newly written logs.
    pub compression: Compression,
}

impl SessionStoreConfig {
    /// Build a store rooted at `root` with zstd compression.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            compression: Compression::Zstd,
        }
    }
}

/// Encode an arbitrary string as one safe path segment (`~XXXX` escapes).
pub fn encode_segment(raw: &str) -> String {
    if raw.is_empty() {
        panic!("cannot encode an empty path segment");
    }
    if raw == "." {
        return "~002E".into();
    }
    if raw == ".." {
        return "~002E~002E".into();
    }
    let mut out = String::with_capacity(raw.len());
    for unit in raw.encode_utf16() {
        let ch = char::from_u32(unit as u32).unwrap_or('\u{fffd}');
        if ch != '~' && matches!(ch, 'A'..='Z' | 'a'..='z' | '0'..='9' | '.' | '_' | '-') {
            out.push(ch);
        } else {
            out.push_str(&format!("~{unit:04X}"));
        }
    }
    out
}

/// Human-navigable project directory key for a cwd.
pub fn project_key(cwd: &str) -> String {
    if cwd.is_empty() {
        panic!("cannot encode an empty project path");
    }
    let mut readable = String::new();
    let mut separator_run = false;
    for unit in cwd.encode_utf16() {
        let ch = char::from_u32(unit as u32).unwrap_or('\u{fffd}');
        if matches!(ch, '/' | '\\' | ':') {
            if !separator_run {
                readable.push('-');
            }
            separator_run = true;
        } else if ch != '~' && matches!(ch, 'A'..='Z' | 'a'..='z' | '0'..='9' | '.' | '_' | '-') {
            readable.push(ch);
            separator_run = false;
        } else {
            readable.push_str(&format!("~{unit:04X}"));
            separator_run = false;
        }
    }
    let slug = readable.trim_start_matches('-');
    let slug = if slug.is_empty() { "root" } else { slug };
    let bounded: String = slug.chars().take(251).collect();
    format!("--{bounded}--")
}

/// Project directory under a configured root.
pub fn project_dir(root: &Path, cwd: Option<&str>) -> PathBuf {
    match cwd {
        Some(cwd) => root.join(project_key(cwd)),
        None => root.join("_no-cwd"),
    }
}

/// Directory owned by one session.
pub fn session_dir(root: &Path, cwd: Option<&str>, id: &str) -> PathBuf {
    project_dir(root, cwd).join(encode_segment(id))
}

/// Full path of the current generation's log.
pub fn log_path(config: &SessionStoreConfig, cwd: Option<&str>, id: &str) -> PathBuf {
    session_dir(&config.root, cwd, id).join(format!(
        "{}{}",
        session_format_log_filename(SESSION_FORMAT_VERSION),
        config.compression.suffix()
    ))
}

/// Immutable validated session metadata (the first log record's logical form).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionHeader {
    pub version: u32,
    pub id: String,
    pub created_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_session: Option<String>,
    pub is_seeded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    pub delegation_depth: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_preset: Option<String>,
}

impl SessionHeader {
    /// A fresh top-level session header.
    pub fn new(id: impl Into<String>, cwd: Option<String>) -> Self {
        Self {
            version: SESSION_FORMAT_VERSION,
            id: id.into(),
            created_at: now_ms(),
            cwd,
            parent_session: None,
            is_seeded: false,
            origin: None,
            delegation_depth: 0,
            agent_preset: None,
        }
    }

    /// Physical first-record JSON (`type: "session"`).
    pub fn to_physical(&self) -> Value {
        let mut value = json!({
            "type": "session",
            "version": self.version,
            "id": self.id,
            "createdAt": self.created_at,
            "isSeeded": self.is_seeded,
            "delegationDepth": self.delegation_depth,
        });
        let object = value.as_object_mut().expect("header is an object");
        if let Some(cwd) = &self.cwd {
            object.insert("cwd".into(), json!(cwd));
        }
        if let Some(parent) = &self.parent_session {
            object.insert("parentSession".into(), json!(parent));
        }
        if let Some(origin) = &self.origin {
            object.insert("origin".into(), json!(origin));
        }
        if let Some(preset) = &self.agent_preset {
            object.insert("agentPreset".into(), json!(preset));
        }
        value
    }

    /// Parse and validate one physical header record.
    pub fn from_physical(value: &Value) -> Result<Self, SessionError> {
        let object = value
            .as_object()
            .ok_or_else(|| SessionError::Format("session header must be an object".into()))?;
        if object.get("type").and_then(Value::as_str) != Some("session") {
            return Err(SessionError::Format(
                "first log record is not a session header".into(),
            ));
        }
        let version = object
            .get("version")
            .and_then(Value::as_u64)
            .ok_or_else(|| SessionError::Format("header lacks version".into()))?
            as u32;
        if version != SESSION_FORMAT_VERSION {
            return Err(SessionError::UnsupportedVersion(version));
        }
        for retired in ["sandboxMode", "approvalPolicy"] {
            if object.contains_key(retired) {
                return Err(SessionError::Format(format!(
                    "header carries retired field {retired}"
                )));
            }
        }
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| SessionError::Format("header lacks id".into()))?
            .to_string();
        let created_at = object
            .get("createdAt")
            .and_then(Value::as_i64)
            .ok_or_else(|| SessionError::Format("header lacks createdAt".into()))?;
        let is_seeded = object
            .get("isSeeded")
            .and_then(Value::as_bool)
            .ok_or_else(|| SessionError::Format("header lacks isSeeded".into()))?;
        let delegation_depth = object
            .get("delegationDepth")
            .and_then(Value::as_u64)
            .ok_or_else(|| SessionError::Format("header lacks delegationDepth".into()))?
            as u32;
        Ok(Self {
            version,
            id,
            created_at,
            cwd: object.get("cwd").and_then(Value::as_str).map(str::to_owned),
            parent_session: object
                .get("parentSession")
                .and_then(Value::as_str)
                .map(str::to_owned),
            is_seeded,
            origin: object
                .get("origin")
                .and_then(Value::as_str)
                .map(str::to_owned),
            delegation_depth,
            agent_preset: object
                .get("agentPreset")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
    }
}

/// One immutable log entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEvent {
    #[serde(rename = "type")]
    pub kind: String,
    pub seq: u64,
    pub time: i64,
    pub data: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ignorable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_op: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_event_seqs: Option<Vec<u64>>,
}

/// Options carried by a message-producing append.
#[derive(Clone, Debug, Default)]
pub struct AppendOptions {
    /// Surface placement; `None` means a log-only event.
    pub surface: Option<SurfaceOp>,
    /// Events cited as sources by a surface replacement.
    pub source_event_seqs: Option<Vec<u64>>,
    /// Marks a record unknown readers may safely skip.
    pub ignorable: bool,
}

/// How an event entered the ordered surface.
#[derive(Clone, Debug, PartialEq)]
pub enum SurfaceOp {
    /// Append at the tail.
    Append,
    /// Replace surface nodes from `start_seq` through `end_seq`.
    Replace { start_seq: u64, end_seq: u64 },
}

impl SurfaceOp {
    fn to_wire(&self) -> Value {
        match self {
            Self::Append => json!("append"),
            Self::Replace { start_seq, end_seq } => {
                json!({ "op": "replace", "startSeq": start_seq, "endSeq": end_seq })
            }
        }
    }
}

/// Session storage failures.
#[derive(Debug)]
pub enum SessionError {
    Io(std::io::Error),
    Format(String),
    UnsupportedVersion(u32),
    AlreadyOwned(String),
    NotFound(String),
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "session io: {error}"),
            Self::Format(message) => write!(f, "session format: {message}"),
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported session format version {version}")
            }
            Self::AlreadyOwned(id) => write!(f, "session \"{id}\" is already owned by a writer"),
            Self::NotFound(id) => write!(f, "session \"{id}\" was not found"),
        }
    }
}

impl std::error::Error for SessionError {}

impl From<std::io::Error> for SessionError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// One restored/created append-only log with its write lease.
pub struct Session {
    header: SessionHeader,
    config: SessionStoreConfig,
    dir: PathBuf,
    path: PathBuf,
    events: Vec<SessionEvent>,
    surface: Vec<u64>,
    next_seq: u64,
    lease: File,
    /// Drops the in-process write claim. OS `unlock` still happens on `lease`.
    _claim: InProcessLease,
    /// The writer's log handle. Kept open for the session's lifetime so every
    /// append writes the same handle instead of reopening the file each time
    /// (Windows Defender can briefly deny access to a file being reopened).
    log: File,
}

impl Session {
    /// Create a new session and publish its header frame.
    pub fn create(config: SessionStoreConfig, header: SessionHeader) -> Result<Self, SessionError> {
        let dir = session_dir(&config.root, header.cwd.as_deref(), &header.id);
        std::fs::create_dir_all(&dir).map_err(|error| io_at(&dir, error))?;
        let (lease, claim) = acquire_lease(&dir.join(LEASE_FILENAME), &header.id)?;
        let path = log_path(&config, header.cwd.as_deref(), &header.id);
        if path.exists() {
            return Err(SessionError::Format(format!(
                "session log already exists at {}",
                path.display()
            )));
        }
        let mut log = OpenOptions::new()
            .create_new(true)
            .append(true)
            .open(&path)
            .map_err(|error| io_at(&path, error))?;
        let header_line = serde_json::to_vec(&header.to_physical())
            .map_err(|error| SessionError::Format(error.to_string()))?;
        let frame = encode_frame(&header_line, config.compression)?;
        log.write_all(&frame).map_err(|error| io_at(&path, error))?;
        if let Err(error) = sync_log(&mut log, &path) {
            return Err(io_at(&path, error));
        }
        Ok(Self {
            header: header.clone(),
            config,
            dir,
            path,
            events: Vec::new(),
            surface: Vec::new(),
            next_seq: 0,
            lease,
            _claim: claim,
            log,
        })
    }

    /// Open and validate an existing session at its known cwd.
    pub fn open(
        config: SessionStoreConfig,
        cwd: Option<&str>,
        id: &str,
    ) -> Result<Self, SessionError> {
        let dir = session_dir(&config.root, cwd, id);
        let path = log_path(&config, cwd, id);
        if !path.exists() {
            return Err(SessionError::NotFound(id.to_string()));
        }
        let (lease, claim) = acquire_lease(&dir.join(LEASE_FILENAME), id)?;
        let (header, events) = read_log(&path)?;
        if header.id != id {
            return Err(SessionError::Format(format!(
                "session log id \"{}\" differs from \"{id}\"",
                header.id
            )));
        }
        let log = OpenOptions::new()
            .append(true)
            .open(&path)
            .map_err(|error| io_at(&path, error))?;
        let mut session = Self {
            header,
            config,
            dir,
            path,
            events: Vec::new(),
            surface: Vec::new(),
            next_seq: 0,
            lease,
            _claim: claim,
            log,
        };
        for event in events {
            session.push_loaded(event)?;
        }
        Ok(session)
    }

    /// Find and open a session by id across every project directory.
    pub fn open_any(config: SessionStoreConfig, id: &str) -> Result<Self, SessionError> {
        let encoded = encode_segment(id);
        let entries = std::fs::read_dir(&config.root)?;
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let candidate = entry.path().join(&encoded);
            let cwd = project_cwd_from_key(entry.file_name().to_str().unwrap_or_default());
            let path = candidate.join(format!(
                "{}{}",
                session_format_log_filename(SESSION_FORMAT_VERSION),
                config.compression.suffix()
            ));
            if path.exists() {
                return Self::open(config, cwd.as_deref(), id);
            }
        }
        Err(SessionError::NotFound(id.to_string()))
    }

    /// Validated header.
    pub fn header(&self) -> &SessionHeader {
        &self.header
    }

    /// Session identity.
    pub fn id(&self) -> &str {
        &self.header.id
    }

    /// Session working directory.
    pub fn cwd(&self) -> Option<&str> {
        self.header.cwd.as_deref()
    }

    /// Session artifact directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Current generation log path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Committed events in log order.
    pub fn events(&self) -> &[SessionEvent] {
        &self.events
    }

    /// Current ordered surface (event seqs).
    pub fn surface(&self) -> &[u64] {
        &self.surface
    }

    /// Next sequence number.
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// Append one event, persist it in its own zstd frame, and return its seq.
    pub fn append(
        &mut self,
        kind: impl Into<String>,
        data: Value,
        options: AppendOptions,
    ) -> Result<u64, SessionError> {
        let seq = self.next_seq;
        let event = SessionEvent {
            kind: kind.into(),
            seq,
            time: now_ms(),
            data,
            ignorable: if options.ignorable { Some(true) } else { None },
            surface_op: options.surface.as_ref().map(SurfaceOp::to_wire),
            source_event_seqs: options.source_event_seqs,
        };
        let mut previous_surface = None;
        if let Some(op) = &options.surface {
            previous_surface = Some(self.surface.clone());
            self.apply_surface(seq, op)?;
        }
        self.events.push(event.clone());
        self.next_seq += 1;
        let line =
            serde_json::to_vec(&event).map_err(|error| SessionError::Format(error.to_string()))?;
        if let Err(error) = self.persist_line(&line) {
            self.events.pop();
            self.next_seq = seq;
            if let Some(previous) = previous_surface {
                self.surface = previous;
            }
            return Err(error);
        }
        Ok(seq)
    }

    /// Append a message-producing surface event.
    pub fn append_surface(
        &mut self,
        kind: impl Into<String>,
        data: Value,
        surface: SurfaceOp,
    ) -> Result<u64, SessionError> {
        self.append(
            kind,
            data,
            AppendOptions {
                surface: Some(surface),
                ..Default::default()
            },
        )
    }

    /// Derive the model-visible message history from the surface.
    pub fn derive_messages(&self) -> Vec<crate::llm::Message> {
        let mut messages = Vec::new();
        for seq in &self.surface {
            let Some(event) = self.events.get(*seq as usize) else {
                continue;
            };
            let value = match event.kind.as_str() {
                "user/message" => Some(event.data.clone()),
                "system/message" | "developer/message" | "assistant/message" => {
                    event.data.get("message").cloned()
                }
                "tool/result" => event.data.get("message").cloned(),
                _ => None,
            };
            if let Some(value) = value {
                if let Ok(message) = serde_json::from_value::<crate::llm::Message>(value) {
                    // Empty system nodes produce no model message.
                    if message.role() == "system" && message.content().is_empty() {
                        continue;
                    }
                    messages.push(message);
                }
            }
        }
        messages
    }

    fn push_loaded(&mut self, event: SessionEvent) -> Result<(), SessionError> {
        if event.seq != self.next_seq {
            return Err(SessionError::Format(format!(
                "event at position {} has seq {}",
                self.next_seq, event.seq
            )));
        }
        if let Some(op) = event.surface_op.clone() {
            let op = decode_surface_op(&op)?;
            self.apply_surface(event.seq, &op)?;
        }
        self.events.push(event);
        self.next_seq += 1;
        Ok(())
    }

    fn apply_surface(&mut self, seq: u64, op: &SurfaceOp) -> Result<(), SessionError> {
        apply_surface_to(&mut self.surface, seq, op)
    }

    fn persist_line(&mut self, line: &[u8]) -> Result<(), SessionError> {
        let frame = encode_frame(line, self.config.compression)?;
        let original_len = self
            .log
            .metadata()
            .map_err(|error| io_at(&self.path, error))?
            .len();
        if let Err(error) = self.log.write_all(&frame) {
            let _ = self.log.set_len(original_len);
            return Err(io_at(&self.path, error));
        }
        if let Err(error) = sync_log(&mut self.log, &self.path) {
            let _ = self.log.set_len(original_len);
            return Err(io_at(&self.path, error));
        }
        Ok(())
    }
}

/// Sync the log and settle for a plain flush when Windows denies
/// `FlushFileBuffers` (Defender / Controlled Folder Access can do this on an
/// otherwise healthy handle). The frame is already written either way.
fn sync_log(log: &mut File, path: &Path) -> std::io::Result<()> {
    match log.sync_all() {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            let _ = log.flush();
            tracing::warn!(
                path = %path.display(),
                "session log sync denied; keeping the written frame: {error}"
            );
            Ok(())
        }
        Err(error) => Err(error),
    }
}

/// Attach the artifact path to an IO error so the UI can show where it failed.
fn io_at(path: &Path, error: std::io::Error) -> SessionError {
    SessionError::Io(std::io::Error::new(
        error.kind(),
        format!("{}: {error}", path.display()),
    ))
}

fn held_leases() -> &'static Mutex<BTreeSet<PathBuf>> {
    static HELD: OnceLock<Mutex<BTreeSet<PathBuf>>> = OnceLock::new();
    HELD.get_or_init(|| Mutex::new(BTreeSet::new()))
}

fn lease_key(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn claim_in_process_lease(path: &Path, id: &str) -> Result<(), SessionError> {
    let key = lease_key(path);
    let mut held = held_leases().lock().expect("session lease set");
    if !held.insert(key) {
        return Err(SessionError::AlreadyOwned(id.to_string()));
    }
    Ok(())
}

fn release_in_process_lease(path: &Path) {
    let key = lease_key(path);
    held_leases()
        .lock()
        .expect("session lease set")
        .remove(&key);
}

/// Take the session's write lease. A fresh `session.lock` is 0 bytes on
/// Windows, and `LockFileEx` reports an empty file as `ERROR_ACCESS_DENIED`
/// (5) instead of `ERROR_LOCK_VIOLATION`; write a stamp first so the lock
/// request sees a real file. When Windows still denies `LockFileEx`, keep the
/// write handle and an in-process claim instead of failing the turn.
fn acquire_lease(lease_path: &Path, id: &str) -> Result<(File, InProcessLease), SessionError> {
    let mut lease = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(lease_path)
        .map_err(|error| io_at(lease_path, error))?;
    if lease.metadata()?.len() == 0 {
        let stamp = format!("pid={} acquired={}\n", std::process::id(), now_ms());
        if let Err(error) = lease.write_all(stamp.as_bytes()) {
            if error.kind() != std::io::ErrorKind::PermissionDenied {
                return Err(io_at(lease_path, error));
            }
        }
        let _ = lease.flush();
    }
    claim_in_process_lease(lease_path, id)?;
    let claim = InProcessLease {
        path: lease_path.to_path_buf(),
    };
    match lease.try_lock() {
        Ok(()) => Ok((lease, claim)),
        Err(std::fs::TryLockError::WouldBlock) => Err(SessionError::AlreadyOwned(id.to_string())),
        Err(std::fs::TryLockError::Error(error))
            if error.kind() == std::io::ErrorKind::PermissionDenied =>
        {
            // LockFileEx ACCESS_DENIED is not lock contention on Windows; the
            // in-process set still prevents a second writer in this process.
            tracing::warn!(
                path = %lease_path.display(),
                "session lock LockFileEx denied; keeping the write handle: {error}"
            );
            Ok((lease, claim))
        }
        Err(std::fs::TryLockError::Error(error)) => Err(io_at(lease_path, error)),
    }
}

fn apply_surface_to(surface: &mut Vec<u64>, seq: u64, op: &SurfaceOp) -> Result<(), SessionError> {
    match op {
        SurfaceOp::Append => surface.push(seq),
        SurfaceOp::Replace { start_seq, end_seq } => {
            let Some(start) = surface.iter().position(|value| value == start_seq) else {
                return Err(SessionError::Format(format!(
                    "surface replace start {start_seq} is not a surface node"
                )));
            };
            let Some(end) = surface.iter().position(|value| value == end_seq) else {
                return Err(SessionError::Format(format!(
                    "surface replace end {end_seq} is not a surface node"
                )));
            };
            if start > end {
                return Err(SessionError::Format(
                    "surface replace range is inverted".into(),
                ));
            }
            surface.splice(start..=end, [seq]);
        }
    }
    Ok(())
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.lease.unlock();
    }
}

struct InProcessLease {
    path: PathBuf,
}

impl Drop for InProcessLease {
    fn drop(&mut self) {
        release_in_process_lease(&self.path);
    }
}

/// Read a session log without taking the write lease. Used to seed a fork from
/// a parent that is still being written; torn final frames are ignored.
pub fn read_session_events(
    config: &SessionStoreConfig,
    cwd: Option<&str>,
    id: &str,
) -> Result<(SessionHeader, Vec<SessionEvent>), SessionError> {
    let path = log_path(config, cwd, id);
    if !path.exists() {
        return Err(SessionError::NotFound(id.to_string()));
    }
    read_log(&path)
}

/// Read a session log by its physical path (used by history backfill which
/// discovers project session directories without decoding their ids).
pub fn read_session_log_file(
    path: &Path,
) -> Result<(SessionHeader, Vec<SessionEvent>), SessionError> {
    read_log(path)
}

/// Rebuild the ordered surface from already-read events. Read-only: no lease
/// is taken, so history replay can run while a turn holds the writer.
pub fn replay_surface(events: &[SessionEvent]) -> Result<Vec<u64>, SessionError> {
    let mut surface = Vec::new();
    for event in events {
        let Some(op) = event.surface_op.as_ref() else {
            continue;
        };
        let op = decode_surface_op(op)?;
        apply_surface_to(&mut surface, event.seq, &op)?;
    }
    Ok(surface)
}

fn project_cwd_from_key(key: &str) -> Option<String> {
    if key == "_no-cwd" {
        return None;
    }
    // The key is intentionally lossy; opening by known cwd is the normal path.
    None
}

fn encode_frame(line: &[u8], compression: Compression) -> Result<Vec<u8>, SessionError> {
    match compression {
        Compression::None => {
            let mut out = Vec::with_capacity(line.len() + 1);
            out.extend_from_slice(line);
            out.push(b'\n');
            Ok(out)
        }
        Compression::Zstd => {
            let mut plain = Vec::with_capacity(line.len() + 1);
            plain.extend_from_slice(line);
            plain.push(b'\n');
            zstd::bulk::compress(&plain, 3).map_err(SessionError::Io)
        }
    }
}

fn decode_surface_op(value: &Value) -> Result<SurfaceOp, SessionError> {
    match value {
        Value::String(marker) if marker == "append" => Ok(SurfaceOp::Append),
        Value::Object(object) => {
            let op = object.get("op").and_then(Value::as_str).unwrap_or("");
            if op != "replace" {
                return Err(SessionError::Format(format!("unknown surface op {op:?}")));
            }
            let start_seq = object
                .get("startSeq")
                .and_then(Value::as_u64)
                .ok_or_else(|| SessionError::Format("surface replace lacks startSeq".into()))?;
            let end_seq = object
                .get("endSeq")
                .and_then(Value::as_u64)
                .ok_or_else(|| SessionError::Format("surface replace lacks endSeq".into()))?;
            Ok(SurfaceOp::Replace { start_seq, end_seq })
        }
        _ => Err(SessionError::Format("invalid surface op".into())),
    }
}

fn read_log(path: &Path) -> Result<(SessionHeader, Vec<SessionEvent>), SessionError> {
    let mut bytes = Vec::new();
    File::open(path)?.read_to_end(&mut bytes)?;
    let plain = if bytes.starts_with(&ZSTD_MAGIC) {
        decompress_frames(&bytes)?
    } else {
        bytes
    };
    let text = String::from_utf8(plain)
        .map_err(|error| SessionError::Format(format!("session log is not UTF-8: {error}")))?;
    let mut lines = text.split('\n');
    let header_line = lines
        .next()
        .ok_or_else(|| SessionError::Format("empty session log".into()))?;
    let header_value: Value = serde_json::from_str(header_line)
        .map_err(|error| SessionError::Format(format!("invalid session header: {error}")))?;
    let header = SessionHeader::from_physical(&header_value)?;
    let mut events = Vec::new();
    let mut expected = 0u64;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(line).map_err(|error| {
            SessionError::Format(format!("invalid session event at seq {expected}: {error}"))
        })?;
        let event: SessionEvent = serde_json::from_value(value)
            .map_err(|error| SessionError::Format(format!("invalid event envelope: {error}")))?;
        if event.seq != expected {
            return Err(SessionError::Format(format!(
                "session log is not dense: expected seq {expected}, found {}",
                event.seq
            )));
        }
        expected += 1;
        events.push(event);
    }
    Ok((header, events))
}

/// Decompress every complete zstd frame; a torn final frame contributes only
/// the frames before it.
fn decompress_frames(bytes: &[u8]) -> Result<Vec<u8>, SessionError> {
    let scan = scan_zstd_frames(bytes)?;
    let mut plain = Vec::new();
    for (start, end) in scan.frames {
        let decoded = zstd::bulk::decompress(&bytes[start..end], 128 * 1024 * 1024)
            .map_err(SessionError::Io)?;
        plain.extend_from_slice(&decoded);
    }
    Ok(plain)
}

struct ZstdScan {
    frames: Vec<(usize, usize)>,
    _torn_start: Option<usize>,
}

fn scan_zstd_frames(buffer: &[u8]) -> Result<ZstdScan, SessionError> {
    let mut frames = Vec::new();
    let mut offset = 0usize;
    while offset < buffer.len() {
        let start = offset;
        if buffer.len() - offset < 4 {
            return Ok(ZstdScan {
                frames,
                _torn_start: Some(start),
            });
        }
        if buffer[offset..offset + 4] != ZSTD_MAGIC {
            return Err(SessionError::Format(format!(
                "corrupt zstd session log: invalid frame magic at byte {offset}"
            )));
        }
        offset += 4;
        if offset == buffer.len() {
            return Ok(ZstdScan {
                frames,
                _torn_start: Some(start),
            });
        }
        let descriptor = buffer[offset];
        offset += 1;
        if descriptor & 0x18 != 0 {
            return Err(SessionError::Format(
                "corrupt zstd session log: reserved frame-header bit".into(),
            ));
        }
        let content_size_flag = descriptor >> 6;
        let single_segment = descriptor & 0x20 != 0;
        let checksum = descriptor & 0x04 != 0;
        let dictionary_flag = descriptor & 0x03;
        let dictionary_bytes = if dictionary_flag == 3 {
            4
        } else {
            dictionary_flag as usize
        };
        let content_size_bytes = if content_size_flag == 0 {
            if single_segment {
                1
            } else {
                0
            }
        } else {
            1usize << content_size_flag
        };
        let remaining_header =
            (if single_segment { 0 } else { 1 }) + dictionary_bytes + content_size_bytes;
        if buffer.len() - offset < remaining_header {
            return Ok(ZstdScan {
                frames,
                _torn_start: Some(start),
            });
        }
        offset += remaining_header;
        loop {
            if buffer.len() - offset < 3 {
                return Ok(ZstdScan {
                    frames,
                    _torn_start: Some(start),
                });
            }
            let block_header = buffer[offset] as usize
                | ((buffer[offset + 1] as usize) << 8)
                | ((buffer[offset + 2] as usize) << 16);
            offset += 3;
            let last_block = block_header & 1 != 0;
            let block_type = (block_header >> 1) & 0x03;
            let block_size = block_header >> 3;
            if block_type == 0x03 {
                return Err(SessionError::Format(
                    "corrupt zstd session log: reserved block type".into(),
                ));
            }
            let payload_bytes = if block_type == 0x01 { 1 } else { block_size };
            if buffer.len() - offset < payload_bytes {
                return Ok(ZstdScan {
                    frames,
                    _torn_start: Some(start),
                });
            }
            offset += payload_bytes;
            if last_block {
                break;
            }
        }
        if checksum {
            if buffer.len() - offset < 4 {
                return Ok(ZstdScan {
                    frames,
                    _torn_start: Some(start),
                });
            }
            offset += 4;
        }
        frames.push((start, offset));
    }
    Ok(ZstdScan {
        frames,
        _torn_start: None,
    })
}

/// Aggregate usage across every `assistant/message` in the log.
pub fn aggregate_usage(events: &[SessionEvent]) -> BTreeMap<(String, String), TokenUsageTotals> {
    let mut totals: BTreeMap<(String, String), TokenUsageTotals> = BTreeMap::new();
    for event in events {
        if event.kind != "assistant/message" {
            continue;
        }
        let Some(usage) = event.data.get("usage") else {
            continue;
        };
        let Ok(usage) = serde_json::from_value::<crate::llm::TokenUsage>(usage.clone()) else {
            continue;
        };
        let message = event.data.get("message");
        let provider = message
            .and_then(|message| message.get("source"))
            .and_then(|source| source.get("provider"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let model = message
            .and_then(|message| message.get("source"))
            .and_then(|source| source.get("model"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let entry = totals.entry((provider, model)).or_default();
        entry.input_tokens += usage.input_tokens;
        entry.output_tokens += usage.output_tokens;
        entry.cache_read_tokens += usage.cache_read_tokens.unwrap_or(0);
        entry.cache_write_tokens += usage.cache_write_tokens.unwrap_or(0);
        entry.reasoning_tokens += usage.reasoning_tokens.unwrap_or(0);
        entry.calls += 1;
    }
    totals
}

/// Summed token buckets for one route.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TokenUsageTotals {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub reasoning_tokens: u64,
    pub calls: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{ContentBlock, Message};

    fn writable_temp_root() -> PathBuf {
        let mut roots = vec![PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target")
            .join("session-tests")];
        roots.push(std::env::temp_dir());
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            roots.push(PathBuf::from(local).join("xgrass-chat").join("test-tmp"));
        }
        if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
            roots.push(PathBuf::from(home).join(".xgrass-chat").join("test-tmp"));
        }
        let mut errors = Vec::new();
        for root in roots {
            let probe = root.join(format!("xgrass-session-probe-{}", std::process::id()));
            match std::fs::create_dir_all(&probe).and_then(|_| {
                std::fs::write(probe.join("ok"), b"ok")?;
                std::fs::remove_dir_all(&probe)
            }) {
                Ok(()) => return root,
                Err(error) => errors.push(format!("{}: {error}", root.display())),
            }
        }
        panic!(
            "no writable directory for session tests: {}",
            errors.join("; ")
        );
    }

    fn temp_root(name: &str) -> PathBuf {
        let dir = writable_temp_root().join(format!(
            "xgrass-harness-session-{name}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn segment_and_project_keys_are_safe() {
        assert_eq!(encode_segment("a/b"), "a~002Fb");
        assert_eq!(encode_segment(".."), "~002E~002E");
        assert_eq!(
            project_key("D:\\Projects\\xgrass-chat"),
            "--D-Projects-xgrass-chat--"
        );
        assert_eq!(project_key("D:/a//b"), "--D-a-b--");
    }

    #[test]
    fn a_session_round_trips_through_zstd_jsonl() {
        let root = temp_root("roundtrip");
        let config = SessionStoreConfig::new(&root);
        let header = SessionHeader::new("sess-1", Some("D:\\work".into()));
        let mut session = Session::create(config.clone(), header).unwrap();
        session
            .append("turn/start", json!({ "turn": 1 }), AppendOptions::default())
            .unwrap();
        let message = Message::user("hello");
        session
            .append_surface(
                "user/message",
                serde_json::to_value(&message).unwrap(),
                SurfaceOp::Append,
            )
            .unwrap();
        session
            .append(
                "turn/end",
                json!({ "turn": 1, "reason": { "kind": "completed" } }),
                AppendOptions::default(),
            )
            .unwrap();
        let derived = session.derive_messages();
        assert_eq!(derived.len(), 1);
        assert_eq!(derived[0].text(""), "hello");
        drop(session);

        let reopened = Session::open(config, Some("D:\\work"), "sess-1").unwrap();
        assert_eq!(reopened.events().len(), 3);
        assert_eq!(reopened.derive_messages()[0].text(""), "hello");
    }

    #[test]
    fn surface_replace_shadows_its_sources() {
        let root = temp_root("replace");
        let config = SessionStoreConfig::new(&root);
        let mut session = Session::create(config, SessionHeader::new("sess-2", None)).unwrap();
        let first = session
            .append_surface(
                "user/message",
                serde_json::to_value(Message::user("one")).unwrap(),
                SurfaceOp::Append,
            )
            .unwrap();
        let second = session
            .append_surface(
                "user/message",
                serde_json::to_value(Message::user("two")).unwrap(),
                SurfaceOp::Append,
            )
            .unwrap();
        let replacement = session
            .append(
                "user/message",
                serde_json::to_value(Message::user("replaced")).unwrap(),
                AppendOptions {
                    surface: Some(SurfaceOp::Replace {
                        start_seq: first,
                        end_seq: second,
                    }),
                    source_event_seqs: Some(vec![first, second]),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(session.surface(), &[replacement]);
        assert_eq!(session.derive_messages()[0].text(""), "replaced");
    }

    #[test]
    fn assistant_usage_is_aggregated_by_route() {
        let root = temp_root("usage");
        let config = SessionStoreConfig::new(&root);
        let mut session = Session::create(config, SessionHeader::new("sess-3", None)).unwrap();
        let message =
            Message::assistant(vec![ContentBlock::text("hi")], "deepseek", "deepseek-chat");
        session
            .append(
                "assistant/message",
                json!({
                    "turn": 1,
                    "step": 1,
                    "message": message,
                    "stream": [],
                    "usage": {
                        "inputTokens": 10,
                        "outputTokens": 3,
                        "cacheReadTokens": 20,
                    }
                }),
                AppendOptions {
                    surface: Some(SurfaceOp::Append),
                    ..Default::default()
                },
            )
            .unwrap();
        let totals = aggregate_usage(session.events());
        let entry = totals
            .get(&("deepseek".to_string(), "deepseek-chat".to_string()))
            .unwrap();
        assert_eq!(entry.input_tokens, 10);
        assert_eq!(entry.cache_read_tokens, 20);
        assert_eq!(entry.calls, 1);
    }

    #[test]
    fn a_zero_byte_lease_file_can_still_be_acquired() {
        let root = temp_root("empty-lease");
        let dir = session_dir(&root, None, "sess-empty");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(LEASE_FILENAME), b"").unwrap();
        let config = SessionStoreConfig::new(&root);
        let session = Session::create(config, SessionHeader::new("sess-empty", None)).unwrap();
        assert!(session.path().exists());
        drop(session);
    }

    #[test]
    fn a_second_writer_cannot_take_the_lease() {
        let root = temp_root("lease");
        let config = SessionStoreConfig::new(&root);
        let session =
            Session::create(config.clone(), SessionHeader::new("sess-lease", None)).unwrap();
        match Session::open(config, None, "sess-lease") {
            Err(SessionError::AlreadyOwned(id)) => assert_eq!(id, "sess-lease"),
            Ok(_) => panic!("second writer opened the session"),
            Err(error) => panic!("expected AlreadyOwned, got {error}"),
        }
        drop(session);
        Session::open(SessionStoreConfig::new(&root), None, "sess-lease").unwrap();
    }

    #[test]
    fn readers_replay_without_taking_the_write_lease() {
        let root = temp_root("readers");
        let config = SessionStoreConfig::new(&root);
        let mut session =
            Session::create(config.clone(), SessionHeader::new("sess-read", None)).unwrap();
        session
            .append_surface(
                "user/message",
                serde_json::to_value(Message::user("hi")).unwrap(),
                SurfaceOp::Append,
            )
            .unwrap();
        let (_header, events) = read_session_events(&config, None, "sess-read").unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(replay_surface(&events).unwrap(), session.surface());
    }

    #[test]
    fn plaintext_mode_is_readable() {
        let root = temp_root("plain");
        let config = SessionStoreConfig {
            root: root.clone(),
            compression: Compression::None,
        };
        let mut session =
            Session::create(config.clone(), SessionHeader::new("sess-4", None)).unwrap();
        session
            .append("turn/start", json!({ "turn": 1 }), AppendOptions::default())
            .unwrap();
        drop(session);
        let reopened = Session::open(config, None, "sess-4").unwrap();
        assert_eq!(reopened.events().len(), 1);
    }
}
