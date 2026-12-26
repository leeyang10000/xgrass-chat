//! Cross-task delivered file catalog for the built-in Library.
//!
//! Workers already merge `summary.files` with the child's `present` calls in
//! `subagent_backend::take_report`. On a successful completion the merged list
//! is recorded here once, before the report is published. The catalog stores
//! opaque ids plus workspace-relative paths and never copies files, versions
//! them, scans workspaces or records `workspace_changes`/diffs/attachments.
//!
//! Reads go through strict workspace containment checks (regular files,
//! component walk, symlink/junction rejection, safe-open handle reuse) so a
//! replaced path or a different workspace cannot escape the current root.

use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

const MAX_TEXT_BYTES: u64 = 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_IMAGE_DIMENSION: u32 = 8192;
const MAX_IMAGE_PIXELS: u64 = 33_000_000;
const PREVIEW_TEXT_LIMIT: usize = MAX_TEXT_BYTES as usize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactError {
    pub code: String,
    pub message: String,
}

impl ArtifactError {
    fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ArtifactError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

pub struct ArtifactStore {
    conn: Mutex<Connection>,
}

struct ArtifactRow {
    id: String,
    workspace_key: String,
    task_id: i64,
    session_id: String,
    delivery_id: String,
    relative_path: String,
    description: String,
    delivered_at: i64,
}

impl ArtifactStore {
    /// Open (or migrate) the persistent artifact catalog under `data_dir`.
    pub fn open(data_dir: &Path) -> Result<Self, ArtifactError> {
        std::fs::create_dir_all(data_dir).map_err(|error| {
            ArtifactError::new(
                "ARTIFACT_INIT_FAILED",
                format!("cannot create artifact directory: {error}"),
            )
        })?;
        let conn = Connection::open(data_dir.join("artifacts.db")).map_err(|error| {
            ArtifactError::new(
                "ARTIFACT_INIT_FAILED",
                format!("cannot open artifact catalog: {error}"),
            )
        })?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|error| ArtifactError::new("ARTIFACT_INIT_FAILED", error.to_string()))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA temp_store=MEMORY;
             CREATE TABLE IF NOT EXISTS artifacts (
                 id              TEXT PRIMARY KEY,
                 workspace_key   TEXT NOT NULL,
                 workspace       TEXT NOT NULL,
                 task_id         INTEGER NOT NULL,
                 session_id      TEXT NOT NULL,
                 delivery_id     TEXT NOT NULL,
                 relative_path   TEXT NOT NULL,
                 normalized_path TEXT NOT NULL,
                 description     TEXT NOT NULL DEFAULT '',
                 delivered_at    INTEGER NOT NULL,
                 UNIQUE(workspace_key, task_id, delivery_id, normalized_path)
             );
             CREATE INDEX IF NOT EXISTS artifacts_workspace_order
                 ON artifacts(workspace_key, delivered_at DESC, id DESC);",
        )
        .map_err(|error| ArtifactError::new("ARTIFACT_INIT_FAILED", error.to_string()))?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Record the merged delivered files of one successful task completion.
    /// Paths are validated against `workspace` and converted to relative paths;
    /// missing or out-of-workspace paths are skipped with a diagnostic rather
    /// than failing the report. Replaying the same `(workspace, task,
    /// delivery, path)` is a no-op.
    pub fn record_delivery(
        &self,
        workspace: &Path,
        task_dir: &Path,
        task_id: i64,
        session_id: &str,
        delivery_id: &str,
        files: &[Value],
    ) -> (usize, Vec<String>) {
        let mut diagnostics = Vec::new();
        let Ok(workspace_canon) = std::fs::canonicalize(workspace) else {
            diagnostics.push("artifact recording skipped: workspace is not accessible".into());
            return (0, diagnostics);
        };
        let workspace_key = workspace_key(&workspace_canon);
        let task_dir_canon = std::fs::canonicalize(task_dir).ok();
        let mut inserted = 0usize;
        let delivered_at = now_millis();
        let conn = self.conn.lock().expect("artifact db lock");
        for file in files {
            let Some(raw_path) = file.get("path").and_then(Value::as_str).map(str::trim) else {
                continue;
            };
            if raw_path.is_empty() {
                continue;
            }
            let description = file
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string();
            let candidate = Path::new(raw_path);
            let absolute = if candidate.is_absolute() {
                candidate.to_path_buf()
            } else if let Some(task_dir) = &task_dir_canon {
                task_dir.join(candidate)
            } else {
                workspace_canon.join(candidate)
            };
            let canonical = match std::fs::canonicalize(&absolute) {
                Ok(path) => path,
                Err(error) => {
                    diagnostics.push(format!(
                        "artifact skipped: path is not accessible ({error})"
                    ));
                    continue;
                }
            };
            if !canonical.starts_with(&workspace_canon) || canonical == workspace_canon {
                diagnostics.push("artifact skipped: path is outside the workspace".into());
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(&canonical) else {
                diagnostics.push("artifact skipped: path is not inspectable".into());
                continue;
            };
            if !meta.file_type().is_file() {
                diagnostics.push("artifact skipped: path is not a regular file".into());
                continue;
            }
            let Ok(relative) = canonical.strip_prefix(&workspace_canon) else {
                continue;
            };
            let relative_path = relative
                .components()
                .filter_map(|component| match component {
                    Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("/");
            if relative_path.is_empty() {
                continue;
            }
            let normalized = normalize_path_key(&relative_path);
            let id = format!("art-{}", uuid::Uuid::new_v4().simple());
            let result = conn.execute(
                "INSERT OR IGNORE INTO artifacts
                 (id, workspace_key, workspace, task_id, session_id, delivery_id,
                  relative_path, normalized_path, description, delivered_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    id,
                    workspace_key,
                    workspace_canon.to_string_lossy().into_owned(),
                    task_id,
                    session_id,
                    delivery_id,
                    relative_path,
                    normalized,
                    description,
                    delivered_at,
                ],
            );
            match result {
                Ok(rows) => inserted += rows,
                Err(error) => diagnostics.push(format!("artifact insert failed: {error}")),
            }
        }
        (inserted, diagnostics)
    }

    /// Delivered files for one exact task delivery batch in this workspace.
    /// Used by history recall so a newer delivery never mixes with older ones.
    pub fn list_delivery(
        &self,
        workspace: &Path,
        task_id: i64,
        delivery_id: &str,
    ) -> Result<Vec<(String, String)>, ArtifactError> {
        let workspace_canon = std::fs::canonicalize(workspace).map_err(|error| {
            ArtifactError::new(
                "WORKSPACE_UNAVAILABLE",
                format!("current workspace is not accessible: {error}"),
            )
        })?;
        let key = workspace_key(&workspace_canon);
        let conn = self.conn.lock().expect("artifact db lock");
        let mut statement = conn
            .prepare(
                "SELECT relative_path, description FROM artifacts
                 WHERE workspace_key = ?1 AND task_id = ?2 AND delivery_id = ?3
                 ORDER BY delivered_at DESC, id DESC",
            )
            .map_err(db_error)?;
        let rows = statement
            .query_map(params![key, task_id, delivery_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(db_error)?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row.map_err(db_error)?);
        }
        Ok(items)
    }

    /// List delivered artifacts for the current workspace, newest first with a
    /// stable id tie-break, optionally filtered by task id.
    pub fn list(
        &self,
        workspace: &Path,
        offset: u64,
        limit: u64,
        task_id: Option<i64>,
    ) -> Result<Value, ArtifactError> {
        let workspace_canon = std::fs::canonicalize(workspace).map_err(|error| {
            ArtifactError::new(
                "WORKSPACE_UNAVAILABLE",
                format!("current workspace is not accessible: {error}"),
            )
        })?;
        let key = workspace_key(&workspace_canon);
        let limit = if limit == 0 { 20 } else { limit.min(100) } as i64;
        let offset = offset.min(i64::MAX as u64) as i64;
        let conn = self.conn.lock().expect("artifact db lock");
        let total: i64 = match task_id {
            Some(task_id) => conn
                .query_row(
                    "SELECT COUNT(*) FROM artifacts WHERE workspace_key = ?1 AND task_id = ?2",
                    params![key, task_id],
                    |row| row.get(0),
                )
                .map_err(db_error)?,
            None => conn
                .query_row(
                    "SELECT COUNT(*) FROM artifacts WHERE workspace_key = ?1",
                    params![key],
                    |row| row.get(0),
                )
                .map_err(db_error)?,
        };
        let mut items = Vec::new();
        let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<Value> {
            Ok(json!({
                "id": row.get::<_, String>(0)?,
                "taskId": row.get::<_, i64>(1)?,
                "sessionId": row.get::<_, String>(2)?,
                "path": row.get::<_, String>(3)?,
                "description": row.get::<_, String>(4)?,
                "deliveredAt": row.get::<_, i64>(5)?,
            }))
        };
        if let Some(task_id) = task_id {
            let mut statement = conn
                .prepare(
                    "SELECT id, task_id, session_id, relative_path, description, delivered_at
                     FROM artifacts WHERE workspace_key = ?1 AND task_id = ?2
                     ORDER BY delivered_at DESC, id DESC LIMIT ?3 OFFSET ?4",
                )
                .map_err(db_error)?;
            let rows = statement
                .query_map(params![key, task_id, limit, offset], map_row)
                .map_err(db_error)?;
            for row in rows {
                items.push(row.map_err(db_error)?);
            }
        } else {
            let mut statement = conn
                .prepare(
                    "SELECT id, task_id, session_id, relative_path, description, delivered_at
                     FROM artifacts WHERE workspace_key = ?1
                     ORDER BY delivered_at DESC, id DESC LIMIT ?2 OFFSET ?3",
                )
                .map_err(db_error)?;
            let rows = statement
                .query_map(params![key, limit, offset], map_row)
                .map_err(db_error)?;
            for row in rows {
                items.push(row.map_err(db_error)?);
            }
        }
        let has_more = !items.is_empty() && offset + (items.len() as i64) < total;
        Ok(json!({
            "items": items,
            "total": total,
            "offset": offset,
            "limit": limit,
            "hasMore": has_more,
        }))
    }

    /// Preview one indexed artifact. Only ids belonging to the current
    /// workspace are visible. Text/Markdown are returned as JSON text with a
    /// 1 MiB cap, PNG/JPEG/WebP are validated and returned as base64 with
    /// decode limits, everything else is metadata only.
    pub fn preview(&self, workspace: &Path, id: &str) -> Result<Value, ArtifactError> {
        let id = id.trim();
        if id.is_empty() || id.len() > 160 {
            return Err(ArtifactError::new("NOT_FOUND", "artifact not found"));
        }
        let workspace_canon = std::fs::canonicalize(workspace).map_err(|error| {
            ArtifactError::new(
                "WORKSPACE_UNAVAILABLE",
                format!("current workspace is not accessible: {error}"),
            )
        })?;
        let key = workspace_key(&workspace_canon);
        let row: Option<ArtifactRow> = {
            let conn = self.conn.lock().expect("artifact db lock");
            conn.query_row(
                "SELECT id, workspace_key, task_id, session_id, delivery_id,
                        relative_path, description, delivered_at
                 FROM artifacts WHERE id = ?1",
                params![id],
                |row| {
                    Ok(ArtifactRow {
                        id: row.get(0)?,
                        workspace_key: row.get(1)?,
                        task_id: row.get(2)?,
                        session_id: row.get(3)?,
                        delivery_id: row.get(4)?,
                        relative_path: row.get(5)?,
                        description: row.get(6)?,
                        delivered_at: row.get(7)?,
                    })
                },
            )
            .optional()
            .map_err(db_error)?
        };
        let Some(row) = row else {
            return Err(ArtifactError::new("NOT_FOUND", "artifact not found"));
        };
        if row.workspace_key != key {
            // Another workspace's artifact is indistinguishable from missing.
            return Err(ArtifactError::new("NOT_FOUND", "artifact not found"));
        }
        let base = json!({
            "id": row.id,
            "taskId": row.task_id,
            "sessionId": row.session_id,
            "deliveryId": row.delivery_id,
            "path": row.relative_path,
            "description": row.description,
            "deliveredAt": row.delivered_at,
        });
        let opened = match open_regular_file_in_workspace(&workspace_canon, &row.relative_path) {
            Ok(opened) => opened,
            Err(error) if error.code == "ARTIFACT_MISSING" => {
                let mut value = base;
                value["status"] = json!("missing");
                return Ok(value);
            }
            Err(error) => return Err(error),
        };
        let size = opened.meta.len();
        let extension = Path::new(&row.relative_path)
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mut value = base;
        value["size"] = json!(size);
        match extension.as_str() {
            "txt" | "md" | "markdown" | "text" | "log" => {
                if size > MAX_TEXT_BYTES * 4 {
                    value["status"] = json!("too_large");
                    value["maxBytes"] = json!(MAX_TEXT_BYTES);
                    value["kind"] = json!("text");
                    return Ok(value);
                }
                let mut bytes = Vec::new();
                opened
                    .file
                    .take(MAX_TEXT_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|error| {
                        ArtifactError::new(
                            "ARTIFACT_READ_FAILED",
                            format!("cannot read artifact: {error}"),
                        )
                    })?;
                let truncated = bytes.len() as u64 > MAX_TEXT_BYTES;
                if truncated {
                    bytes.truncate(MAX_TEXT_BYTES as usize);
                }
                let text = String::from_utf8_lossy(&bytes);
                let text: String = text.chars().take(PREVIEW_TEXT_LIMIT).collect();
                value["status"] = json!("ok");
                value["kind"] = json!("text");
                value["mime"] = json!(if extension == "md" || extension == "markdown" {
                    "text/markdown"
                } else {
                    "text/plain"
                });
                value["text"] = json!(text);
                value["truncated"] = json!(truncated);
                Ok(value)
            }
            "png" | "jpg" | "jpeg" | "webp" => {
                if size > MAX_IMAGE_BYTES {
                    value["status"] = json!("too_large");
                    value["maxBytes"] = json!(MAX_IMAGE_BYTES);
                    value["kind"] = json!("image");
                    return Ok(value);
                }
                let mut bytes = Vec::with_capacity(size as usize);
                opened
                    .file
                    .take(MAX_IMAGE_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|error| {
                        ArtifactError::new(
                            "ARTIFACT_READ_FAILED",
                            format!("cannot read artifact: {error}"),
                        )
                    })?;
                let Some((mime, width, height)) = sniff_image(&bytes) else {
                    value["status"] = json!("unsupported");
                    value["kind"] = json!("metadata");
                    return Ok(value);
                };
                if width == 0
                    || height == 0
                    || width > MAX_IMAGE_DIMENSION
                    || height > MAX_IMAGE_DIMENSION
                    || (width as u64) * (height as u64) > MAX_IMAGE_PIXELS
                {
                    value["status"] = json!("too_large");
                    value["kind"] = json!("image");
                    value["width"] = json!(width);
                    value["height"] = json!(height);
                    return Ok(value);
                }
                value["status"] = json!("ok");
                value["kind"] = json!("image");
                value["mime"] = json!(mime);
                value["width"] = json!(width);
                value["height"] = json!(height);
                value["base64"] = json!(base64::engine::general_purpose::STANDARD.encode(&bytes));
                Ok(value)
            }
            _ => {
                value["status"] = json!("ok");
                value["kind"] = json!("metadata");
                Ok(value)
            }
        }
    }
}

fn db_error(error: rusqlite::Error) -> ArtifactError {
    ArtifactError::new("ARTIFACT_DB_FAILED", error.to_string())
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn workspace_key(canonical: &Path) -> String {
    let raw = canonical.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        raw.to_lowercase()
    } else {
        raw
    }
}

fn normalize_path_key(relative: &str) -> String {
    let normalized = relative.replace('\\', "/");
    if cfg!(windows) {
        normalized.to_lowercase()
    } else {
        normalized
    }
}

struct OpenedArtifact {
    file: std::fs::File,
    meta: std::fs::Metadata,
}

/// Validate a workspace-relative path and return the canonical absolute file.
/// Used by Library UI import/reindex as well as artifact previews.
pub fn resolve_workspace_file(root: &Path, relative: &str) -> Result<PathBuf, ArtifactError> {
    let root_canon = std::fs::canonicalize(root).map_err(|error| {
        ArtifactError::new(
            "WORKSPACE_UNAVAILABLE",
            format!("workspace is not accessible: {error}"),
        )
    })?;
    let relative = validate_relative_artifact_path(relative)?;
    let opened = open_relative_checked(&root_canon, &relative)?;
    drop(opened);
    Ok(root_canon.join(relative))
}

fn open_regular_file_in_workspace(
    root_canon: &Path,
    relative: &str,
) -> Result<OpenedArtifact, ArtifactError> {
    let relative = validate_relative_artifact_path(relative)?;
    open_relative_checked(root_canon, &relative)
}

fn validate_relative_artifact_path(raw: &str) -> Result<PathBuf, ArtifactError> {
    let raw = raw.trim();
    if raw.is_empty() || raw.contains('\0') {
        return Err(ArtifactError::new(
            "PATH_ESCAPE",
            "path must be a non-empty workspace-relative path",
        ));
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(ArtifactError::new(
            "PATH_ESCAPE",
            "path must be relative to the workspace",
        ));
    }
    // UNC, device namespaces and drive-relative/absolute prefixes.
    if raw.starts_with("\\\\") || raw.starts_with("//") || raw.starts_with("\\??\\") {
        return Err(ArtifactError::new(
            "PATH_ESCAPE",
            "device or UNC paths are not allowed",
        ));
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(ArtifactError::new(
            "PATH_ESCAPE",
            "drive-qualified paths are not allowed",
        ));
    }
    let mut relative = PathBuf::new();
    for part in raw.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => {
                return Err(ArtifactError::new(
                    "PATH_ESCAPE",
                    "path must not contain '..'",
                ))
            }
            part if part.contains(':') || part.contains('\0') => {
                return Err(ArtifactError::new(
                    "PATH_ESCAPE",
                    "path contains an invalid segment",
                ))
            }
            part if is_windows_device_name(part) => {
                return Err(ArtifactError::new(
                    "PATH_ESCAPE",
                    "reserved device names are not allowed",
                ))
            }
            part => relative.push(part),
        }
    }
    if relative.as_os_str().is_empty() {
        return Err(ArtifactError::new(
            "PATH_ESCAPE",
            "path must name a file inside the workspace",
        ));
    }
    Ok(relative)
}

fn is_windows_device_name(part: &str) -> bool {
    let stem = part
        .split('.')
        .next()
        .unwrap_or(part)
        .trim()
        .to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0')
}

fn is_reparse_or_symlink(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

fn open_relative_checked(
    root_canon: &Path,
    relative: &Path,
) -> Result<OpenedArtifact, ArtifactError> {
    // Walk every component with symlink_metadata so symlink/junction escapes
    // are rejected before the final open.
    let mut current = root_canon.to_path_buf();
    let components: Vec<_> = relative.components().collect();
    for (index, component) in components.iter().enumerate() {
        let Component::Normal(part) = component else {
            return Err(ArtifactError::new("PATH_ESCAPE", "invalid path component"));
        };
        current.push(part);
        let meta = match std::fs::symlink_metadata(&current) {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(ArtifactError::new(
                    "ARTIFACT_MISSING",
                    "artifact file is missing",
                ))
            }
            Err(_) => {
                return Err(ArtifactError::new(
                    "ARTIFACT_MISSING",
                    "artifact file is not accessible",
                ))
            }
        };
        if is_reparse_or_symlink(&meta) {
            return Err(ArtifactError::new(
                "PATH_ESCAPE",
                "symlinks, junctions and reparse points are not allowed",
            ));
        }
        if index + 1 == components.len() {
            if !meta.file_type().is_file() {
                return Err(ArtifactError::new(
                    "ARTIFACT_MISSING",
                    "artifact path is not a regular file",
                ));
            }
        } else if !meta.file_type().is_dir() {
            return Err(ArtifactError::new(
                "ARTIFACT_MISSING",
                "artifact parent is not a directory",
            ));
        }
    }
    let canonical = std::fs::canonicalize(&current)
        .map_err(|_| ArtifactError::new("ARTIFACT_MISSING", "artifact file is not accessible"))?;
    if !canonical.starts_with(root_canon) || canonical == root_canon {
        return Err(ArtifactError::new(
            "PATH_ESCAPE",
            "artifact path escapes the workspace",
        ));
    }
    let file = std::fs::File::open(&canonical)
        .map_err(|_| ArtifactError::new("ARTIFACT_MISSING", "artifact file is not accessible"))?;
    let meta = file
        .metadata()
        .map_err(|_| ArtifactError::new("ARTIFACT_READ_FAILED", "cannot inspect artifact file"))?;
    if !meta.is_file() {
        return Err(ArtifactError::new(
            "ARTIFACT_MISSING",
            "artifact path is not a regular file",
        ));
    }
    Ok(OpenedArtifact { file, meta })
}

/// Validate PNG/JPEG/WebP magic bytes and decode dimensions from headers only.
/// Returns `(mime, width, height)` or `None` when the bytes are not a
/// supported image.
fn sniff_image(bytes: &[u8]) -> Option<(&'static str, u32, u32)> {
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        return Some(("image/png", width, height));
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        let mut index = 2usize;
        while index + 4 <= bytes.len() {
            if bytes[index] != 0xFF {
                index += 1;
                continue;
            }
            while index < bytes.len() && bytes[index] == 0xFF {
                index += 1;
            }
            if index >= bytes.len() {
                break;
            }
            let marker = bytes[index];
            index += 1;
            if marker == 0xD8 || marker == 0xD9 || (0xD0..=0xD7).contains(&marker) {
                continue;
            }
            if index + 2 > bytes.len() {
                break;
            }
            let length = u16::from_be_bytes([bytes[index], bytes[index + 1]]) as usize;
            if length < 2 || index + length > bytes.len() {
                break;
            }
            let is_sof = matches!(
                marker,
                0xC0 | 0xC1
                    | 0xC2
                    | 0xC3
                    | 0xC5
                    | 0xC6
                    | 0xC7
                    | 0xC9
                    | 0xCA
                    | 0xCB
                    | 0xCD
                    | 0xCE
                    | 0xCF
            );
            if is_sof && length >= 7 {
                let height = u16::from_be_bytes([bytes[index + 3], bytes[index + 4]]) as u32;
                let width = u16::from_be_bytes([bytes[index + 5], bytes[index + 6]]) as u32;
                return Some(("image/jpeg", width, height));
            }
            index += length;
        }
        return None;
    }
    if bytes.len() >= 30 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        match &bytes[12..16] {
            b"VP8X" if bytes.len() >= 30 => {
                let width =
                    1 + (u32::from_le_bytes([bytes[24], bytes[25], bytes[26], 0]) & 0x00FF_FFFF);
                let height =
                    1 + (u32::from_le_bytes([bytes[27], bytes[28], bytes[29], 0]) & 0x00FF_FFFF);
                return Some(("image/webp", width, height));
            }
            b"VP8 " if bytes.len() >= 30 => {
                if bytes[23] != 0x9D || bytes[24] != 0x01 || bytes[25] != 0x2A {
                    return None;
                }
                let width = (u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF) as u32;
                let height = (u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF) as u32;
                return Some(("image/webp", width, height));
            }
            b"VP8L" if bytes.len() >= 25 && bytes[20] == 0x2F => {
                let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
                let width = (bits & 0x3FFF) + 1;
                let height = ((bits >> 14) & 0x3FFF) + 1;
                return Some(("image/webp", width, height));
            }
            _ => return None,
        }
    }
    None
}

/// Artifact store shared by the chat core and the Library host bridge.
pub type SharedArtifactStore = std::sync::Arc<ArtifactStore>;

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xgrass-artifacts-{label}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn records_dedupes_relative_paths_and_lists_cross_task() {
        let root = temp_dir("record");
        let data = root.join("data");
        let work = root.join("work");
        let task_a = work.join("tasks/1");
        let task_b = work.join("tasks/2");
        std::fs::create_dir_all(&task_a).unwrap();
        std::fs::create_dir_all(&task_b).unwrap();
        std::fs::write(task_a.join("report.md"), "# A").unwrap();
        std::fs::write(task_b.join("report.md"), "# B").unwrap();
        let store = ArtifactStore::open(&data).unwrap();
        let files = vec![json!({
            "path": task_a.join("report.md").to_string_lossy(),
            "description": "task a report"
        })];
        let (inserted, diags) =
            store.record_delivery(&work, &task_a, 1, "s1", "delivery-1", &files);
        assert_eq!(inserted, 1, "{diags:?}");
        let (again, _) = store.record_delivery(&work, &task_a, 1, "s1", "delivery-1", &files);
        assert_eq!(again, 0);
        let files_b = vec![json!({
            "path": task_b.join("report.md").to_string_lossy(),
            "description": "task b report"
        })];
        let (inserted, _) = store.record_delivery(&work, &task_b, 2, "s2", "delivery-2", &files_b);
        assert_eq!(inserted, 1);
        let listed = store.list(&work, 0, 10, None).unwrap();
        assert_eq!(listed["total"], 2);
        assert_eq!(listed["items"][0]["path"], "tasks/2/report.md");
        let filtered = store.list(&work, 0, 10, Some(1)).unwrap();
        assert_eq!(filtered["total"], 1);
        assert_eq!(filtered["items"][0]["path"], "tasks/1/report.md");
        // A different workspace sees nothing and cannot preview old ids.
        let other = root.join("other");
        std::fs::create_dir_all(&other).unwrap();
        assert_eq!(store.list(&other, 0, 10, None).unwrap()["total"], 0);
        let id = filtered["items"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(store.preview(&other, &id).unwrap_err().code, "NOT_FOUND");
        // Missing file reports missing without exposing absolute paths.
        std::fs::remove_file(task_a.join("report.md")).unwrap();
        let preview = store.preview(&work, &id).unwrap();
        assert_eq!(preview["status"], "missing");
        let text = preview.to_string();
        assert!(!text.contains(&root.to_string_lossy().to_string()));
        // The index survives a store reopen (restart).
        drop(store);
        let store = ArtifactStore::open(&data).unwrap();
        let listed = store.list(&work, 0, 10, None).unwrap();
        assert_eq!(listed["total"], 2);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn preview_escapes_and_replaced_paths_are_rejected() {
        let root = temp_dir("preview");
        let work = root.join("work");
        std::fs::create_dir_all(work.join("sub")).unwrap();
        std::fs::write(work.join("notes.md"), "hello").unwrap();
        let store = ArtifactStore::open(&root.join("data")).unwrap();
        let (inserted, _) = store.record_delivery(
            &work,
            &work,
            1,
            "s",
            "d",
            &[json!({ "path": work.join("notes.md").to_string_lossy() })],
        );
        assert_eq!(inserted, 1);
        let id = store.list(&work, 0, 5, None).unwrap()["items"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let preview = store.preview(&work, &id).unwrap();
        assert_eq!(preview["kind"], "text");
        assert_eq!(preview["text"], "hello");
        // Replace the file with a directory: preview must not follow it.
        std::fs::remove_file(work.join("notes.md")).unwrap();
        std::fs::create_dir_all(work.join("notes.md")).unwrap();
        assert_eq!(store.preview(&work, &id).unwrap()["status"], "missing");
        for path in [
            "../escape",
            "/abs",
            "C:/x",
            "\\\\server\\share\\x",
            "a/../b",
            "CON",
        ] {
            assert!(
                resolve_workspace_file(&work, path).is_err(),
                "expected reject for {path}"
            );
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn preview_caps_text_and_validates_png_headers() {
        let root = temp_dir("caps");
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let big = vec![b'a'; (MAX_TEXT_BYTES + 10) as usize];
        std::fs::write(work.join("big.txt"), &big).unwrap();
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png.extend_from_slice(&[0, 0, 0, 13]);
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&2u32.to_be_bytes());
        png.extend_from_slice(&3u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        std::fs::write(work.join("tiny.png"), &png).unwrap();
        std::fs::write(work.join("fake.png"), b"not an image").unwrap();
        let store = ArtifactStore::open(&root.join("data")).unwrap();
        let (inserted, _) = store.record_delivery(
            &work,
            &work,
            1,
            "s",
            "d",
            &[
                json!({ "path": work.join("big.txt").to_string_lossy() }),
                json!({ "path": work.join("tiny.png").to_string_lossy() }),
                json!({ "path": work.join("fake.png").to_string_lossy() }),
            ],
        );
        assert_eq!(inserted, 3);
        let items = store.list(&work, 0, 10, None).unwrap();
        let by_path = |name: &str| {
            items["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["path"] == name)
                .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let text = store.preview(&work, &by_path("big.txt")).unwrap();
        assert_eq!(text["truncated"], true);
        assert_eq!(text["kind"], "text");
        let image = store.preview(&work, &by_path("tiny.png")).unwrap();
        assert_eq!(image["kind"], "image");
        assert_eq!(image["width"], 2);
        assert_eq!(image["height"], 3);
        let fake = store.preview(&work, &by_path("fake.png")).unwrap();
        assert_eq!(fake["kind"], "metadata");
        assert_eq!(fake["status"], "unsupported");
        let _ = std::fs::remove_dir_all(root);
    }
}
