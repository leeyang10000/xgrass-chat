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

use std::collections::HashSet;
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
    data_dir: PathBuf,
    backfilled: Mutex<HashSet<String>>,
}

/// Optional delivery context captured with one task completion.
#[derive(Debug, Clone, Default)]
pub struct ArtifactDeliveryMeta {
    /// Worker report title recorded with the delivery, when any.
    pub title: String,
    /// Task instruction/source text recorded with the delivery, when any.
    pub source: String,
    /// Original delivery time in epoch milliseconds; defaults to now.
    pub delivered_at: Option<i64>,
}

/// List/query filters for delivered artifacts in the current workspace.
#[derive(Debug, Clone, Default)]
pub struct ArtifactFilter {
    pub task_id: Option<i64>,
    pub search: String,
    /// `text`, `image`, `pdf`, `document`, `sheet`, `slide`, `other`.
    pub kind: String,
    /// `24h`, `7d`, `30d` or empty for all time.
    pub since: String,
    pub offset: u64,
    pub limit: u64,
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
    title: String,
    source: String,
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
        // Additive migration for catalogs created before delivery context was
        // stored. Existing rows keep their ids, paths and timestamps.
        let existing: Vec<String> = {
            let mut statement = conn
                .prepare("PRAGMA table_info(artifacts)")
                .map_err(|error| ArtifactError::new("ARTIFACT_INIT_FAILED", error.to_string()))?;
            let rows = statement
                .query_map([], |row| row.get::<_, String>(1))
                .map_err(|error| ArtifactError::new("ARTIFACT_INIT_FAILED", error.to_string()))?;
            let mut columns = Vec::new();
            for row in rows {
                columns.push(row.map_err(|error| {
                    ArtifactError::new("ARTIFACT_INIT_FAILED", error.to_string())
                })?);
            }
            columns
        };
        for (column, ddl) in [
            (
                "title",
                "ALTER TABLE artifacts ADD COLUMN title TEXT NOT NULL DEFAULT ''",
            ),
            (
                "source",
                "ALTER TABLE artifacts ADD COLUMN source TEXT NOT NULL DEFAULT ''",
            ),
        ] {
            if !existing.iter().any(|name| name == column) {
                conn.execute_batch(ddl).map_err(|error| {
                    ArtifactError::new("ARTIFACT_INIT_FAILED", error.to_string())
                })?;
            }
        }
        Ok(Self {
            conn: Mutex::new(conn),
            data_dir: data_dir.to_path_buf(),
            backfilled: Mutex::new(HashSet::new()),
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
        self.record_delivery_with_meta(
            workspace,
            task_dir,
            task_id,
            session_id,
            delivery_id,
            files,
            &ArtifactDeliveryMeta::default(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_delivery_with_meta(
        &self,
        workspace: &Path,
        task_dir: &Path,
        task_id: i64,
        session_id: &str,
        delivery_id: &str,
        files: &[Value],
        meta: &ArtifactDeliveryMeta,
    ) -> (usize, Vec<String>) {
        let mut diagnostics = Vec::new();
        let Ok(workspace_canon) = std::fs::canonicalize(workspace) else {
            diagnostics.push("artifact recording skipped: workspace is not accessible".into());
            return (0, diagnostics);
        };
        let workspace_key = workspace_key(&workspace_canon);
        let task_dir_canon = std::fs::canonicalize(task_dir).ok();
        let mut inserted = 0usize;
        let delivered_at = meta.delivered_at.unwrap_or_else(now_millis);
        let title = meta.title.trim();
        let source = meta.source.trim();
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
            } else {
                let under_task = task_dir_canon
                    .as_ref()
                    .map(|task_dir| task_dir.join(candidate));
                match under_task {
                    Some(path) if path.exists() => path,
                    Some(path) => {
                        if workspace_canon.join(candidate).exists() {
                            workspace_canon.join(candidate)
                        } else {
                            path
                        }
                    }
                    None => workspace_canon.join(candidate),
                }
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
            let Ok(meta_file) = std::fs::symlink_metadata(&canonical) else {
                diagnostics.push("artifact skipped: path is not inspectable".into());
                continue;
            };
            if !meta_file.file_type().is_file() {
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
                  relative_path, normalized_path, description, delivered_at, title, source)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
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
                    title,
                    source,
                ],
            );
            match result {
                Ok(rows) => inserted += rows,
                Err(error) => diagnostics.push(format!("artifact insert failed: {error}")),
            }
        }
        (inserted, diagnostics)
    }

    /// Backfill historical completed deliveries for the current workspace from
    /// its main session logs. Only explicitly recorded task reports with files
    /// are considered; workspace files are never scanned and attachments,
    /// temporary files or code changes are never mixed in. Runs once per
    /// workspace per process; repeated calls are also idempotent at the DB
    /// unique key, preserving the original delivery time.
    pub fn backfill_workspace(&self, workspace: &Path) -> (usize, usize) {
        let key = match std::fs::canonicalize(workspace) {
            Ok(canon) => workspace_key(&canon),
            Err(_) => return (0, 0),
        };
        {
            let mut done = self.backfilled.lock().expect("backfill lock");
            if !done.insert(key) {
                return (0, 0);
            }
        }
        let deliveries = crate::recall::workspace_report_deliveries(&self.data_dir, workspace);
        let mut inserted = 0usize;
        let mut seen = 0usize;
        // Process in bounded batches so one huge history does not hold the
        // store lock or delay startup indefinitely.
        for delivery in deliveries.chunks(50) {
            for report in delivery {
                seen += 1;
                let task_dir = workspace.join("tasks").join(report.task_id.to_string());
                let meta = ArtifactDeliveryMeta {
                    title: report.title.clone(),
                    source: report.source.clone(),
                    delivered_at: Some(report.delivered_at),
                };
                let (count, _) = self.record_delivery_with_meta(
                    workspace,
                    &task_dir,
                    report.task_id,
                    &report.session_id,
                    &report.delivery_id,
                    &report.files,
                    &meta,
                );
                inserted += count;
            }
        }
        (inserted, seen)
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
        self.list_filtered(
            workspace,
            &ArtifactFilter {
                task_id,
                offset,
                limit: if limit == 0 { 20 } else { limit },
                ..ArtifactFilter::default()
            },
        )
    }

    /// Delivered-file counts keyed by task for the current workspace. Used by
    /// the read-only Tasks snapshot so each row shows its delivery count
    /// without fetching full artifact details.
    pub fn counts_by_task(
        &self,
        workspace: &Path,
    ) -> Result<std::collections::HashMap<i64, u64>, ArtifactError> {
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
                "SELECT task_id, COUNT(*) FROM artifacts
                 WHERE workspace_key = ?1 GROUP BY task_id",
            )
            .map_err(db_error)?;
        let rows = statement
            .query_map(params![key], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(db_error)?;
        let mut counts = std::collections::HashMap::new();
        for row in rows {
            let (task_id, count) = row.map_err(db_error)?;
            counts.insert(task_id, count.max(0) as u64);
        }
        Ok(counts)
    }

    /// Delivered-file count of one task in the current workspace.
    pub fn count_for_task(&self, workspace: &Path, task_id: i64) -> Result<u64, ArtifactError> {
        let workspace_canon = std::fs::canonicalize(workspace).map_err(|error| {
            ArtifactError::new(
                "WORKSPACE_UNAVAILABLE",
                format!("current workspace is not accessible: {error}"),
            )
        })?;
        let key = workspace_key(&workspace_canon);
        let conn = self.conn.lock().expect("artifact db lock");
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM artifacts WHERE workspace_key = ?1 AND task_id = ?2",
                params![key, task_id],
                |row| row.get(0),
            )
            .map_err(db_error)?;
        Ok(count.max(0) as u64)
    }

    /// Filtered listing for the Library UI: search across file name,
    /// description, task source and task id; filter by type and recent time.
    /// Everything is filtered before pagination and totals.
    pub fn list_filtered(
        &self,
        workspace: &Path,
        filter: &ArtifactFilter,
    ) -> Result<Value, ArtifactError> {
        let workspace_canon = std::fs::canonicalize(workspace).map_err(|error| {
            ArtifactError::new(
                "WORKSPACE_UNAVAILABLE",
                format!("current workspace is not accessible: {error}"),
            )
        })?;
        let key = workspace_key(&workspace_canon);
        let limit = if filter.limit == 0 {
            20
        } else {
            filter.limit.min(100)
        } as i64;
        let offset = filter.offset.min(i64::MAX as u64) as i64;
        let now = now_millis();
        let since_cutoff = match filter.since.trim() {
            "24h" => Some(now - 24 * 60 * 60 * 1000),
            "7d" => Some(now - 7 * 24 * 60 * 60 * 1000),
            "30d" => Some(now - 30 * 24 * 60 * 60 * 1000),
            _ => None,
        };
        let needle = filter.search.trim().to_lowercase();
        let kind_filter = filter.kind.trim().to_lowercase();
        let conn = self.conn.lock().expect("artifact db lock");
        let mut statement = conn
            .prepare(
                "SELECT id, workspace_key, task_id, session_id, delivery_id,
                        relative_path, normalized_path, description, delivered_at,
                        title, source
                 FROM artifacts WHERE workspace_key = ?1
                 ORDER BY delivered_at DESC, id DESC",
            )
            .map_err(db_error)?;
        let rows = statement
            .query_map(params![key], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, i64>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                ))
            })
            .map_err(db_error)?;
        let mut matched = Vec::new();
        let mut source_tasks: Vec<(i64, String, String)> = Vec::new();
        for row in rows {
            let (
                id,
                _workspace_key,
                task_id,
                session_id,
                delivery_id,
                relative_path,
                normalized_path,
                description,
                delivered_at,
                title,
                source,
            ) = row.map_err(db_error)?;
            if let Some(wanted_task) = filter.task_id {
                if task_id != wanted_task {
                    continue;
                }
            }
            if let Some(cutoff) = since_cutoff {
                if delivered_at < cutoff {
                    continue;
                }
            }
            let kind = file_kind(&relative_path);
            if !kind_filter.is_empty() && kind != kind_filter {
                continue;
            }
            if !needle.is_empty() {
                let haystack =
                    format!("{relative_path}\n{description}\n{title}\n{source}\n#{task_id}")
                        .to_lowercase();
                if !haystack.contains(&needle) {
                    continue;
                }
            }
            if !source_tasks.iter().any(|(id, _, _)| *id == task_id) {
                source_tasks.push((task_id, title.clone(), source.clone()));
            }
            matched.push(json!({
                "id": id,
                "taskId": task_id,
                "sessionId": session_id,
                "deliveryId": delivery_id,
                "path": relative_path,
                "normalizedPath": normalized_path,
                "filename": file_name(&relative_path),
                "kind": kind,
                "type": file_type_label(&relative_path),
                "description": description,
                "title": title,
                "source": source,
                "deliveredAt": delivered_at,
            }));
        }
        // Keep each path's delivery history count on every row so the list can
        // show that the same path was delivered multiple times.
        let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for item in &matched {
            if let Some(path) = item.get("normalizedPath").and_then(Value::as_str) {
                *counts.entry(path.to_string()).or_default() += 1;
            }
        }
        for item in &mut matched {
            if let Some(object) = item.as_object_mut() {
                let key = object
                    .get("normalizedPath")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                object.insert(
                    "deliveryCount".into(),
                    json!(counts.get(&key).copied().unwrap_or(1)),
                );
            }
        }
        let total = matched.len();
        let start = offset as usize;
        let items: Vec<Value> = matched
            .into_iter()
            .skip(start)
            .take(limit as usize)
            .collect();
        let has_more = !items.is_empty() && start + items.len() < total;
        source_tasks.sort_by(|left, right| right.0.cmp(&left.0));
        let sources: Vec<Value> = source_tasks
            .into_iter()
            .map(|(task_id, title, source)| {
                json!({ "taskId": task_id, "title": title, "source": source })
            })
            .collect();
        Ok(json!({
            "items": items,
            "total": total,
            "offset": offset,
            "limit": limit,
            "hasMore": has_more,
            "sources": sources,
        }))
    }

    /// Preview one indexed artifact. Only ids belonging to the current
    /// workspace are visible. Text/Markdown are returned as JSON text with a
    /// 1 MiB cap; images are validated and returned as base64 with decode
    /// limits; HTML/audio/video/PDF return their preview kind (the UI fetches
    /// bytes from `/download`); Office documents and archives are parsed on
    /// the server into JSON. Everything else is metadata only. The preview
    /// always reads the current file at the path, never a historical snapshot;
    /// the returned `deliveries` list shows each time that path was delivered.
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
                        relative_path, description, delivered_at, title, source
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
                        title: row.get(8)?,
                        source: row.get(9)?,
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
        let deliveries = {
            let conn = self.conn.lock().expect("artifact db lock");
            let mut statement = conn
                .prepare(
                    "SELECT id, task_id, session_id, delivery_id, description, delivered_at,
                            title, source
                     FROM artifacts
                     WHERE workspace_key = ?1 AND normalized_path = ?2
                     ORDER BY delivered_at DESC, id DESC",
                )
                .map_err(db_error)?;
            let normalized = normalize_path_key(&row.relative_path);
            let rows = statement
                .query_map(params![key, normalized], |row| {
                    Ok(json!({
                        "id": row.get::<_, String>(0)?,
                        "taskId": row.get::<_, i64>(1)?,
                        "sessionId": row.get::<_, String>(2)?,
                        "deliveryId": row.get::<_, String>(3)?,
                        "description": row.get::<_, String>(4)?,
                        "deliveredAt": row.get::<_, i64>(5)?,
                        "title": row.get::<_, String>(6)?,
                        "source": row.get::<_, String>(7)?,
                    }))
                })
                .map_err(db_error)?;
            let mut list = Vec::new();
            for entry in rows {
                list.push(entry.map_err(db_error)?);
            }
            for entry in &mut list {
                if let Some(object) = entry.as_object_mut() {
                    object.insert(
                        "current".into(),
                        json!(object.get("id").and_then(Value::as_str) == Some(row.id.as_str())),
                    );
                }
            }
            list
        };
        let base = json!({
            "id": row.id,
            "taskId": row.task_id,
            "sessionId": row.session_id,
            "deliveryId": row.delivery_id,
            "path": row.relative_path,
            "filename": file_name(&row.relative_path),
            "kind": file_kind(&row.relative_path),
            "type": file_type_label(&row.relative_path),
            "description": row.description,
            "title": row.title,
            "source": row.source,
            "deliveredAt": row.delivered_at,
            "currentFile": true,
            "deliveries": deliveries,
        });
        let mut opened = match open_regular_file_in_workspace(&workspace_canon, &row.relative_path)
        {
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
        let filename = file_name(&row.relative_path);
        if let Some(archive_kind) = crate::archive::ArchiveKind::from_name(&filename) {
            value["kind"] = json!("archive");
            if size > MAX_DOWNLOAD_BYTES {
                value["status"] = json!("too_large");
                value["maxBytes"] = json!(MAX_DOWNLOAD_BYTES);
                return Ok(value);
            }
            match crate::archive::list_archive_file(opened.file, archive_kind) {
                Ok(listing) => {
                    value["status"] = json!("ok");
                    value["archive"] = serde_json::to_value(&listing).map_err(|error| {
                        ArtifactError::new(
                            "ARTIFACT_READ_FAILED",
                            format!("cannot encode archive listing: {error}"),
                        )
                    })?;
                }
                Err(crate::archive::ArchiveError::Encrypted) => {
                    value["status"] = json!("unsupported");
                    value["error"] = json!("encrypted");
                }
                Err(error) => {
                    value["status"] = json!("unsupported");
                    value["error"] = json!(error.to_string());
                }
            }
            return Ok(value);
        }
        match extension.as_str() {
            "html" | "htm" => {
                if size > MAX_DOWNLOAD_BYTES {
                    value["status"] = json!("too_large");
                    value["maxBytes"] = json!(MAX_DOWNLOAD_BYTES);
                } else {
                    value["status"] = json!("ok");
                }
                value["kind"] = json!("html");
                Ok(value)
            }
            "pdf" => {
                mark_download_kind(&mut value, "pdf", Some("application/pdf"), size);
                Ok(value)
            }
            "docx" => {
                fill_office_preview(
                    &mut value,
                    &mut opened.file,
                    size,
                    "docx",
                    crate::artifact_preview::preview_docx,
                )?;
                Ok(value)
            }
            "xlsx" => {
                fill_office_preview(
                    &mut value,
                    &mut opened.file,
                    size,
                    "xlsx",
                    crate::artifact_preview::preview_xlsx,
                )?;
                Ok(value)
            }
            "pptx" => {
                fill_office_preview(
                    &mut value,
                    &mut opened.file,
                    size,
                    "pptx",
                    crate::artifact_preview::preview_pptx,
                )?;
                Ok(value)
            }
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg" | "avif" | "ico" => {
                if size > MAX_IMAGE_BYTES {
                    value["status"] = json!("too_large");
                    value["maxBytes"] = json!(MAX_IMAGE_BYTES);
                    value["kind"] = json!("image");
                    return Ok(value);
                }
                let Some(bytes) = read_artifact_bytes(&mut opened.file, MAX_IMAGE_BYTES)? else {
                    value["status"] = json!("too_large");
                    value["maxBytes"] = json!(MAX_IMAGE_BYTES);
                    value["kind"] = json!("image");
                    return Ok(value);
                };
                let Some((mime, dimensions)) = sniff_image(&bytes) else {
                    value["status"] = json!("unsupported");
                    value["kind"] = json!("metadata");
                    return Ok(value);
                };
                if let Some((width, height)) = dimensions {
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
                    value["width"] = json!(width);
                    value["height"] = json!(height);
                }
                value["status"] = json!("ok");
                value["kind"] = json!("image");
                value["mime"] = json!(mime);
                value["base64"] = json!(base64::engine::general_purpose::STANDARD.encode(&bytes));
                Ok(value)
            }
            _ if audio_mime(&extension).is_some() => {
                mark_download_kind(&mut value, "audio", audio_mime(&extension), size);
                Ok(value)
            }
            _ if video_mime(&extension).is_some() => {
                mark_download_kind(&mut value, "video", video_mime(&extension), size);
                Ok(value)
            }
            _ if is_text_extension(&extension) => {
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
            _ => {
                value["status"] = json!("ok");
                value["kind"] = json!("metadata");
                Ok(value)
            }
        }
    }

    /// Read the current file bytes for an explicit open/download action,
    /// bounded to keep responses reasonable. Only current-workspace ids.
    pub fn download(&self, workspace: &Path, id: &str) -> Result<Value, ArtifactError> {
        let workspace_canon = std::fs::canonicalize(workspace).map_err(|error| {
            ArtifactError::new(
                "WORKSPACE_UNAVAILABLE",
                format!("current workspace is not accessible: {error}"),
            )
        })?;
        let key = workspace_key(&workspace_canon);
        let row: Option<(String, String)> = {
            let conn = self.conn.lock().expect("artifact db lock");
            conn.query_row(
                "SELECT workspace_key, relative_path FROM artifacts WHERE id = ?1",
                params![id.trim()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(db_error)?
        };
        let Some((row_key, relative)) = row else {
            return Err(ArtifactError::new("NOT_FOUND", "artifact not found"));
        };
        if row_key != key {
            return Err(ArtifactError::new("NOT_FOUND", "artifact not found"));
        }
        let mut opened = open_regular_file_in_workspace(&workspace_canon, &relative)?;
        let size = opened.meta.len();
        if size > MAX_DOWNLOAD_BYTES {
            return Err(ArtifactError::new(
                "ARTIFACT_TOO_LARGE",
                format!("file is larger than {} bytes", MAX_DOWNLOAD_BYTES),
            ));
        }
        let mut bytes = Vec::with_capacity(size as usize);
        opened.file.read_to_end(&mut bytes).map_err(|error| {
            ArtifactError::new(
                "ARTIFACT_READ_FAILED",
                format!("cannot read artifact: {error}"),
            )
        })?;
        Ok(json!({
            "id": id.trim(),
            "filename": file_name(&relative),
            "size": size,
            "mime": mime_for_path(&relative),
            "base64": base64::engine::general_purpose::STANDARD.encode(&bytes),
        }))
    }

    /// Resolve one indexed artifact to its validated current workspace-
    /// relative path and canonical absolute path. Used when saving an artifact
    /// into a personal knowledge-base collection (by id only, never a path).
    pub fn resolve_artifact(
        &self,
        workspace: &Path,
        id: &str,
    ) -> Result<(String, PathBuf, Value), ArtifactError> {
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
                        relative_path, description, delivered_at, title, source
                 FROM artifacts WHERE id = ?1",
                params![id.trim()],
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
                        title: row.get(8)?,
                        source: row.get(9)?,
                    })
                },
            )
            .optional()
            .map_err(db_error)?
        };
        let Some(row) = row.filter(|row| row.workspace_key == key) else {
            return Err(ArtifactError::new("NOT_FOUND", "artifact not found"));
        };
        let opened = open_regular_file_in_workspace(&workspace_canon, &row.relative_path)?;
        drop(opened);
        let absolute = workspace_canon.join(&row.relative_path);
        let info = json!({
            "id": row.id,
            "taskId": row.task_id,
            "deliveryId": row.delivery_id,
            "title": row.title,
            "source": row.source,
            "description": row.description,
            "deliveredAt": row.delivered_at,
        });
        Ok((row.relative_path, absolute, info))
    }
}

const MAX_DOWNLOAD_BYTES: u64 = 64 * 1024 * 1024;

fn read_artifact_bytes(
    file: &mut std::fs::File,
    limit: u64,
) -> Result<Option<Vec<u8>>, ArtifactError> {
    let mut bytes = Vec::new();
    file.by_ref()
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| {
            ArtifactError::new(
                "ARTIFACT_READ_FAILED",
                format!("cannot read artifact: {error}"),
            )
        })?;
    if bytes.len() as u64 > limit {
        return Ok(None);
    }
    Ok(Some(bytes))
}

fn mark_download_kind(value: &mut Value, kind: &str, mime: Option<&'static str>, size: u64) {
    value["kind"] = json!(kind);
    if size > MAX_DOWNLOAD_BYTES {
        value["status"] = json!("too_large");
        value["maxBytes"] = json!(MAX_DOWNLOAD_BYTES);
        return;
    }
    value["status"] = json!("ok");
    if let Some(mime) = mime {
        value["mime"] = json!(mime);
    }
}

fn fill_office_preview(
    value: &mut Value,
    file: &mut std::fs::File,
    size: u64,
    kind: &str,
    parse: fn(&[u8]) -> Result<Value, String>,
) -> Result<(), ArtifactError> {
    value["kind"] = json!(kind);
    if size > MAX_DOWNLOAD_BYTES {
        value["status"] = json!("too_large");
        value["maxBytes"] = json!(MAX_DOWNLOAD_BYTES);
        return Ok(());
    }
    let Some(bytes) = read_artifact_bytes(file, MAX_DOWNLOAD_BYTES)? else {
        value["status"] = json!("too_large");
        value["maxBytes"] = json!(MAX_DOWNLOAD_BYTES);
        return Ok(());
    };
    match parse(&bytes) {
        Ok(parsed) => {
            if let (Some(destination), Some(source)) = (value.as_object_mut(), parsed.as_object()) {
                for (key, item) in source {
                    destination.insert(key.clone(), item.clone());
                }
                destination.insert("status".into(), json!("ok"));
            }
        }
        Err(error) => {
            value["status"] = json!("unsupported");
            value["error"] = json!(error);
        }
    }
    Ok(())
}

fn is_text_extension(extension: &str) -> bool {
    matches!(
        extension,
        "txt"
            | "md"
            | "markdown"
            | "text"
            | "log"
            | "json"
            | "jsonc"
            | "csv"
            | "tsv"
            | "toml"
            | "yaml"
            | "yml"
            | "xml"
            | "ini"
            | "conf"
            | "cfg"
            | "env"
            | "css"
            | "scss"
            | "less"
            | "js"
            | "jsx"
            | "ts"
            | "tsx"
            | "mjs"
            | "cjs"
            | "vue"
            | "svelte"
            | "py"
            | "rs"
            | "go"
            | "java"
            | "kt"
            | "kts"
            | "c"
            | "cc"
            | "cpp"
            | "h"
            | "hpp"
            | "cs"
            | "rb"
            | "php"
            | "swift"
            | "sh"
            | "bash"
            | "zsh"
            | "ps1"
            | "bat"
            | "sql"
            | "r"
            | "lua"
            | "pl"
            | "pm"
            | "dart"
            | "scala"
            | "clj"
            | "ex"
            | "exs"
            | "hs"
            | "fs"
            | "vb"
            | "graphql"
            | "gql"
            | "proto"
            | "hcl"
            | "tf"
            | "nix"
            | "gradle"
            | "mk"
            | "makefile"
    )
}

fn audio_mime(extension: &str) -> Option<&'static str> {
    Some(match extension {
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "opus" => "audio/ogg",
        "weba" => "audio/webm",
        "mid" | "midi" => "audio/midi",
        _ => return None,
    })
}

fn video_mime(extension: &str) -> Option<&'static str> {
    Some(match extension {
        "mp4" => "video/mp4",
        "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "ogv" => "video/ogg",
        "wmv" => "video/x-ms-wmv",
        "flv" => "video/x-flv",
        "3gp" => "video/3gpp",
        _ => return None,
    })
}

fn file_name(relative: &str) -> String {
    relative.rsplit('/').next().unwrap_or(relative).to_string()
}

fn extension_of(relative: &str) -> String {
    Path::new(relative)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn file_kind(relative: &str) -> &'static str {
    match extension_of(relative).as_str() {
        "txt" | "md" | "markdown" | "text" | "log" | "json" | "csv" | "tsv" => "text",
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "avif" | "ico" => "image",
        "pdf" => "pdf",
        "doc" | "docx" | "odt" | "rtf" => "document",
        "xls" | "xlsx" | "ods" | "csv2" => "sheet",
        "ppt" | "pptx" | "odp" => "slide",
        _ => "other",
    }
}

fn file_type_label(relative: &str) -> String {
    let ext = extension_of(relative);
    if ext.is_empty() {
        "file".into()
    } else {
        ext.to_ascii_uppercase()
    }
}

fn mime_for_path(relative: &str) -> &'static str {
    let extension = extension_of(relative);
    if let Some(mime) = audio_mime(&extension) {
        return mime;
    }
    if let Some(mime) = video_mime(&extension) {
        return mime;
    }
    if relative.to_ascii_lowercase().ends_with(".tar.gz") || extension == "gz" {
        return "application/gzip";
    }
    match extension.as_str() {
        "md" | "markdown" => "text/markdown",
        "txt" | "text" | "log" => "text/plain",
        "json" | "jsonc" => "application/json",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "zip" => "application/zip",
        "tar" => "application/x-tar",
        "tgz" => "application/gzip",
        _ => "application/octet-stream",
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

/// Validate image magic/root bytes and decode dimensions from headers only.
/// Returns `(mime, Option<(width, height)>)`; vector/unknown-size formats
/// return `None` dimensions, or `None` when the bytes are not a supported
/// image.
fn sniff_image(bytes: &[u8]) -> Option<(&'static str, Option<(u32, u32)>)> {
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        return Some(("image/png", Some((width, height))));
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
                return Some(("image/jpeg", Some((width, height))));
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
                return Some(("image/webp", Some((width, height))));
            }
            b"VP8 " if bytes.len() >= 30 => {
                if bytes[23] != 0x9D || bytes[24] != 0x01 || bytes[25] != 0x2A {
                    return None;
                }
                let width = (u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF) as u32;
                let height = (u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF) as u32;
                return Some(("image/webp", Some((width, height))));
            }
            b"VP8L" if bytes.len() >= 25 && bytes[20] == 0x2F => {
                let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
                let width = (bits & 0x3FFF) + 1;
                let height = ((bits >> 14) & 0x3FFF) + 1;
                return Some(("image/webp", Some((width, height))));
            }
            _ => return None,
        }
    }
    if bytes.len() >= 10 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        let width = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
        let height = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
        return Some(("image/gif", Some((width, height))));
    }
    if bytes.len() >= 26 && &bytes[0..2] == b"BM" {
        let width = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
        let height = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]);
        let width = width.unsigned_abs();
        let height = height.unsigned_abs();
        if width > 0 && height > 0 {
            return Some(("image/bmp", Some((width, height))));
        }
        return None;
    }
    if bytes.len() >= 22 && bytes[0] == 0 && bytes[1] == 0 && bytes[2] == 1 && bytes[3] == 0 {
        let count = u16::from_le_bytes([bytes[4], bytes[5]]);
        if count > 0 {
            let width = if bytes[6] == 0 { 256 } else { bytes[6] as u32 };
            let height = if bytes[7] == 0 { 256 } else { bytes[7] as u32 };
            return Some(("image/x-icon", Some((width, height))));
        }
        return None;
    }
    if is_avif(bytes) {
        return Some(("image/avif", avif_dimensions(bytes)));
    }
    if looks_like_svg(bytes) {
        return Some(("image/svg+xml", None));
    }
    None
}

fn is_avif(bytes: &[u8]) -> bool {
    if bytes.len() < 12 || &bytes[4..8] != b"ftyp" {
        return false;
    }
    let box_size = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let end = if box_size == 0 || box_size > bytes.len() {
        bytes.len()
    } else {
        box_size
    };
    let brand = &bytes[8..12];
    if brand == b"avif" || brand == b"avis" {
        return true;
    }
    let mut offset = 16usize;
    while offset + 4 <= end {
        let candidate = &bytes[offset..offset + 4];
        if candidate == b"avif" || candidate == b"avis" {
            return true;
        }
        offset += 4;
    }
    false
}

fn avif_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let position = bytes.windows(4).position(|window| window == b"ispe")?;
    let end = position.checked_add(16)?;
    if end > bytes.len() {
        return None;
    }
    let width = u32::from_be_bytes(bytes[position + 8..position + 12].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[position + 12..position + 16].try_into().ok()?);
    if width == 0 || height == 0 {
        None
    } else {
        Some((width, height))
    }
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    let prefix = &bytes[..bytes.len().min(64 * 1024)];
    let text = String::from_utf8_lossy(prefix);
    let mut rest = text.trim_start_matches('\u{feff}').trim_start();
    loop {
        if rest.starts_with("<?") {
            let Some(end) = rest.find("?>") else {
                return false;
            };
            rest = rest[end + 2..].trim_start();
        } else if rest.starts_with("<!--") {
            let Some(end) = rest.find("-->") else {
                return false;
            };
            rest = rest[end + 3..].trim_start();
        } else if rest
            .get(..9)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("<!doctype"))
        {
            let Some(end) = rest.find('>') else {
                return false;
            };
            rest = rest[end + 1..].trim_start();
        } else {
            break;
        }
    }
    if !rest
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("<svg"))
    {
        return false;
    }
    matches!(
        rest.as_bytes().get(4),
        Some(b' ') | Some(b'\t') | Some(b'\r') | Some(b'\n') | Some(b'>') | Some(b'/')
    )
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
        let (inserted, diags) = store.record_delivery_with_meta(
            &work,
            &task_a,
            1,
            "s1",
            "delivery-1",
            &files,
            &ArtifactDeliveryMeta {
                delivered_at: Some(1_000),
                ..ArtifactDeliveryMeta::default()
            },
        );
        assert_eq!(inserted, 1, "{diags:?}");
        let (again, _) = store.record_delivery(&work, &task_a, 1, "s1", "delivery-1", &files);
        assert_eq!(again, 0);
        let files_b = vec![json!({
            "path": task_b.join("report.md").to_string_lossy(),
            "description": "task b report"
        })];
        let (inserted, _) = store.record_delivery_with_meta(
            &work,
            &task_b,
            2,
            "s2",
            "delivery-2",
            &files_b,
            &ArtifactDeliveryMeta {
                delivered_at: Some(2_000),
                ..ArtifactDeliveryMeta::default()
            },
        );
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

    #[test]
    fn backfill_history_is_idempotent_workspace_scoped_and_preserves_legacy_time() {
        use xgrass_harness::session::{AppendOptions, Session, SessionHeader, SessionStoreConfig};
        let root = temp_dir("backfill");
        let data = root.join("data");
        let work_a = root.join("work-a");
        let work_b = root.join("work-b");
        std::fs::create_dir_all(work_a.join("tasks/1")).unwrap();
        std::fs::create_dir_all(work_b.join("tasks/2")).unwrap();
        let file_a = work_a.join("tasks/1/report.md");
        let file_b = work_b.join("tasks/2/report.md");
        std::fs::write(&file_a, "# A").unwrap();
        std::fs::write(&file_b, "# B").unwrap();
        let store = SessionStoreConfig::new(data.join("sessions"));
        let cwd_a = work_a.to_string_lossy().into_owned();
        let mut session_a =
            Session::create(store.clone(), SessionHeader::new("main-a", Some(cwd_a))).unwrap();
        session_a
            .append(
                "assistant/message",
                json!({
                    "taskReport": {
                        "taskId": 1,
                        "reportId": "delivery-a",
                        "status": "completed",
                        "title": "A title",
                        "task": "Task A",
                        "files": [{ "path": file_a.to_string_lossy(), "description": "a report" }]
                    }
                }),
                AppendOptions::default(),
            )
            .unwrap();
        drop(session_a);
        let cwd_b = work_b.to_string_lossy().into_owned();
        let mut session_b =
            Session::create(store, SessionHeader::new("main-b", Some(cwd_b))).unwrap();
        // Legacy completion without reportId: accepted only with explicit
        // task, completed status and concrete files, with a stable legacy id.
        session_b
            .append(
                "assistant/message",
                json!({
                    "taskReport": {
                        "taskId": 2,
                        "status": "completed",
                        "title": "B title",
                        "task": "Task B",
                        "files": [{ "path": file_b.to_string_lossy() }]
                    }
                }),
                AppendOptions::default(),
            )
            .unwrap();
        // Incomplete reports and reports without files are ignored.
        session_b
            .append(
                "assistant/message",
                json!({
                    "taskReport": {
                        "taskId": 2,
                        "reportId": "failed-b",
                        "status": "failed",
                        "files": [{ "path": file_b.to_string_lossy() }]
                    }
                }),
                AppendOptions::default(),
            )
            .unwrap();
        drop(session_b);

        let store_a = ArtifactStore::open(&data).unwrap();
        let (inserted, seen) = store_a.backfill_workspace(&work_a);
        assert_eq!(seen, 1);
        assert_eq!(inserted, 1);
        let list = store_a.list(&work_a, 0, 10, None).unwrap();
        assert_eq!(list["total"], 1);
        assert_eq!(list["items"][0]["title"], "A title");
        assert_eq!(list["items"][0]["deliveryId"], "delivery-a");
        let original_time = list["items"][0]["deliveredAt"].as_i64().unwrap();
        assert!(original_time > 0);
        // Workspace B reports never appear in workspace A.
        assert!(!list.to_string().contains("Task B"));
        // Fresh store for the same workspace runs backfill again: idempotent.
        drop(store_a);
        let store_a = ArtifactStore::open(&data).unwrap();
        let (inserted, _) = store_a.backfill_workspace(&work_a);
        assert_eq!(inserted, 0);
        assert_eq!(store_a.list(&work_a, 0, 10, None).unwrap()["total"], 1);
        // Workspace B gets its legacy delivery, preserving the event time and
        // staying idempotent on a second store/backfill.
        let store_b = ArtifactStore::open(&data).unwrap();
        let (inserted, seen) = store_b.backfill_workspace(&work_b);
        assert_eq!(seen, 1);
        assert_eq!(inserted, 1);
        let list_b = store_b.list(&work_b, 0, 10, None).unwrap();
        let first_b = list_b["items"][0].clone();
        assert_eq!(
            first_b["deliveryId"],
            first_b["deliveryId"].as_str().unwrap()
        );
        assert!(first_b["deliveryId"]
            .as_str()
            .unwrap()
            .starts_with("legacy-main-b-"));
        drop(store_b);
        let store_b = ArtifactStore::open(&data).unwrap();
        assert_eq!(store_b.backfill_workspace(&work_b).0, 0);
        drop(store_b);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn same_path_multiple_deliveries_keep_history_and_current_preview_reads_current_file() {
        let root = temp_dir("multi-delivery");
        let work = root.join("work");
        std::fs::create_dir_all(work.join("tasks/1")).unwrap();
        let file = work.join("tasks/1/report.md");
        std::fs::write(&file, "version one").unwrap();
        let store = ArtifactStore::open(&root.join("data")).unwrap();
        store.record_delivery_with_meta(
            &work,
            &work.join("tasks/1"),
            1,
            "s1",
            "delivery-1",
            &[json!({ "path": file.to_string_lossy(), "description": "first" })],
            &ArtifactDeliveryMeta {
                title: "First".into(),
                source: "Task one".into(),
                delivered_at: Some(1_000),
            },
        );
        std::fs::write(&file, "version two").unwrap();
        store.record_delivery_with_meta(
            &work,
            &work.join("tasks/1"),
            1,
            "s1",
            "delivery-2",
            &[json!({ "path": file.to_string_lossy(), "description": "second" })],
            &ArtifactDeliveryMeta {
                title: "Second".into(),
                source: "Task one".into(),
                delivered_at: Some(2_000),
            },
        );
        let listed = store
            .list_filtered(
                &work,
                &ArtifactFilter {
                    kind: "text".into(),
                    limit: 10,
                    ..ArtifactFilter::default()
                },
            )
            .unwrap();
        assert_eq!(listed["total"], 2);
        assert_eq!(listed["items"][0]["deliveryCount"], 2);
        let newest_id = listed["items"][0]["id"].as_str().unwrap().to_string();
        let oldest_id = listed["items"][1]["id"].as_str().unwrap().to_string();
        let preview = store.preview(&work, &newest_id).unwrap();
        assert_eq!(preview["text"], "version two");
        assert_eq!(preview["currentFile"], true);
        let deliveries = preview["deliveries"].as_array().unwrap();
        assert_eq!(deliveries.len(), 2);
        assert_eq!(deliveries[0]["id"], newest_id);
        assert_eq!(deliveries[0]["current"], true);
        assert_eq!(deliveries[1]["current"], false);
        // Opening the older delivery still previews the current file, labelled
        // with its own delivery metadata.
        let old_preview = store.preview(&work, &oldest_id).unwrap();
        assert_eq!(old_preview["text"], "version two");
        assert_eq!(old_preview["deliveryId"], "delivery-1");
        let filtered = store.backfill_workspace(&work);
        assert_eq!(filtered, (0, 0));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn preview_html_keeps_kind_and_download_returns_the_whole_document() {
        let root = temp_dir("html");
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let mut html =
            String::from("<!doctype html><html><head><title>doudizhu</title></head><body><script>");
        html.push_str(&"var cards = [];\n".repeat(80_000));
        html.push_str("</script><p>END_MARKER</p></body></html>");
        assert!(html.len() as u64 > MAX_TEXT_BYTES);
        let path = work.join("doudizhu.html");
        std::fs::write(&path, &html).unwrap();
        let store = ArtifactStore::open(&root.join("data")).unwrap();
        store.record_delivery(
            &work,
            &work,
            1,
            "s",
            "d",
            &[json!({ "path": path.to_string_lossy() })],
        );
        let id = store.list(&work, 0, 5, None).unwrap()["items"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let preview = store.preview(&work, &id).unwrap();
        assert_eq!(preview["kind"], "html");
        assert_eq!(preview["status"], "ok");
        assert!(
            preview.get("text").is_none(),
            "HTML preview never embeds truncated text"
        );
        let download = store.download(&work, &id).unwrap();
        assert_eq!(download["mime"], "text/html");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(download["base64"].as_str().unwrap())
            .unwrap();
        assert_eq!(bytes.len(), html.len());
        let text = String::from_utf8(bytes).unwrap();
        assert!(
            text == html,
            "downloaded HTML must match the whole document"
        );
        assert!(text.ends_with("END_MARKER</p></body></html>"));

        // The byte cap matches the host preview limit (64 MiB).
        let huge = work.join("huge.html");
        let file = std::fs::File::create(&huge).unwrap();
        file.set_len(MAX_DOWNLOAD_BYTES + 1).unwrap();
        drop(file);
        store.record_delivery(
            &work,
            &work,
            2,
            "s",
            "d2",
            &[json!({ "path": huge.to_string_lossy() })],
        );
        let huge_id = store.list(&work, 0, 10, None).unwrap()["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["path"] == "huge.html")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let too_large = store.preview(&work, &huge_id).unwrap();
        assert_eq!(too_large["status"], "too_large");
        assert_eq!(too_large["kind"], "html");
        assert_eq!(too_large["maxBytes"], MAX_DOWNLOAD_BYTES);
        assert_eq!(
            store.download(&work, &huge_id).unwrap_err().code,
            "ARTIFACT_TOO_LARGE"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn preview_archive_lists_entries_without_reading_contents() {
        use std::io::{Cursor, Write};
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.add_directory("src/", options).unwrap();
        writer.start_file("src/secret.txt", options).unwrap();
        writer.write_all(b"TOP_SECRET_CONTENT").unwrap();
        let zip_bytes = writer.finish().unwrap().into_inner();

        let root = temp_dir("archive");
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let path = work.join("bundle.zip");
        std::fs::write(&path, zip_bytes).unwrap();
        let store = ArtifactStore::open(&root.join("data")).unwrap();
        store.record_delivery(
            &work,
            &work,
            1,
            "s",
            "d",
            &[json!({ "path": path.to_string_lossy() })],
        );
        let id = store.list(&work, 0, 5, None).unwrap()["items"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let preview = store.preview(&work, &id).unwrap();
        assert_eq!(preview["kind"], "archive");
        assert_eq!(preview["status"], "ok");
        assert_eq!(preview["archive"]["format"], "zip");
        let entries = preview["archive"]["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["name"], "src/");
        assert_eq!(entries[0]["directory"], true);
        assert_eq!(entries[1]["name"], "src/secret.txt");
        assert_eq!(entries[1]["size"], 18);
        assert!(!preview.to_string().contains("TOP_SECRET_CONTENT"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn preview_accepts_gif_bmp_svg_ico_and_avif_images() {
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&2u16.to_le_bytes());
        gif.extend_from_slice(&3u16.to_le_bytes());
        gif.extend_from_slice(&[0; 8]);
        let mut bmp = vec![0u8; 54];
        bmp[0] = b'B';
        bmp[1] = b'M';
        bmp[18..22].copy_from_slice(&4i32.to_le_bytes());
        bmp[22..26].copy_from_slice(&(-5i32).to_le_bytes());
        let svg = br#"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" width="4" height="5"></svg>"#;
        let mut ico = vec![0u8; 22];
        ico[2] = 1;
        ico[4] = 1;
        ico[6] = 16;
        ico[7] = 16;
        let mut avif = Vec::new();
        avif.extend_from_slice(&20u32.to_be_bytes());
        avif.extend_from_slice(b"ftypavif");
        avif.extend_from_slice(&[0, 0, 0, 0]);
        avif.extend_from_slice(b"mif1");

        let root = temp_dir("images");
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        for (name, bytes) in [
            ("a.gif", gif.as_slice()),
            ("b.bmp", bmp.as_slice()),
            ("c.svg", svg.as_slice()),
            ("d.ico", ico.as_slice()),
            ("e.avif", avif.as_slice()),
        ] {
            std::fs::write(work.join(name), bytes).unwrap();
        }
        let files: Vec<Value> = ["a.gif", "b.bmp", "c.svg", "d.ico", "e.avif"]
            .iter()
            .map(|name| json!({ "path": work.join(name).to_string_lossy() }))
            .collect();
        let store = ArtifactStore::open(&root.join("data")).unwrap();
        store.record_delivery(&work, &work, 1, "s", "d", &files);
        let items = store.list(&work, 0, 10, None).unwrap();
        let by_path = |name: &str| {
            let id = items["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["path"] == name)
                .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string();
            store.preview(&work, &id).unwrap()
        };
        let expected = [
            ("a.gif", "image/gif", Some((2, 3))),
            ("b.bmp", "image/bmp", Some((4, 5))),
            ("c.svg", "image/svg+xml", None),
            ("d.ico", "image/x-icon", Some((16, 16))),
            ("e.avif", "image/avif", None),
        ];
        for (name, mime, dimensions) in expected {
            let preview = by_path(name);
            assert_eq!(preview["status"], "ok", "{name}");
            assert_eq!(preview["kind"], "image", "{name}");
            assert_eq!(preview["mime"], mime, "{name}");
            if let Some((width, height)) = dimensions {
                assert_eq!(preview["width"], width, "{name}");
                assert_eq!(preview["height"], height, "{name}");
            }
        }
        let _ = std::fs::remove_dir_all(root);
    }

    fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::{Cursor, Write};
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, data) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn preview_classifies_media_code_and_office_payloads() {
        let root = temp_dir("kinds");
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("song.mp3"), b"ID3").unwrap();
        std::fs::write(work.join("clip.mp4"), b"ftyp").unwrap();
        std::fs::write(work.join("doc.pdf"), b"%PDF-1.4\n").unwrap();
        std::fs::write(work.join("main.rs"), b"fn main() {}\n").unwrap();
        let xlsx = zip_bytes(&[
            (
                "[Content_Types].xml",
                br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
                  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
                  <Default Extension="xml" ContentType="application/xml"/>
                  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
                  <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
                </Types>"#,
            ),
            (
                "_rels/.rels",
                br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
                  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
                </Relationships>"#,
            ),
            (
                "xl/workbook.xml",
                br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
                  <sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets>
                </workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
                  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
                </Relationships>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
                  <sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Hello</t></is></c></row></sheetData>
                </worksheet>"#,
            ),
        ]);
        std::fs::write(work.join("table.xlsx"), xlsx).unwrap();
        let docx = zip_bytes(&[(
            "word/document.xml",
            br#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hi</w:t></w:r></w:p></w:body></w:document>"#,
        )]);
        std::fs::write(work.join("note.docx"), docx).unwrap();

        let store = ArtifactStore::open(&root.join("data")).unwrap();
        let files: Vec<Value> = [
            "song.mp3",
            "clip.mp4",
            "doc.pdf",
            "main.rs",
            "table.xlsx",
            "note.docx",
        ]
        .iter()
        .map(|name| json!({ "path": work.join(name).to_string_lossy() }))
        .collect();
        store.record_delivery(&work, &work, 1, "s", "d", &files);
        let items = store.list(&work, 0, 10, None).unwrap();
        let by_path = |name: &str| {
            let id = items["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["path"] == name)
                .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string();
            store.preview(&work, &id).unwrap()
        };

        let audio = by_path("song.mp3");
        assert_eq!(audio["kind"], "audio");
        assert_eq!(audio["status"], "ok");
        assert_eq!(audio["mime"], "audio/mpeg");
        assert!(audio.get("base64").is_none());

        let video = by_path("clip.mp4");
        assert_eq!(video["kind"], "video");
        assert_eq!(video["mime"], "video/mp4");

        let pdf = by_path("doc.pdf");
        assert_eq!(pdf["kind"], "pdf");
        assert_eq!(pdf["status"], "ok");

        let rust = by_path("main.rs");
        assert_eq!(rust["kind"], "text");
        assert_eq!(rust["text"], "fn main() {}\n");

        let sheet = by_path("table.xlsx");
        assert_eq!(sheet["kind"], "xlsx");
        assert_eq!(sheet["status"], "ok");
        assert_eq!(sheet["sheets"][0]["rows"][0][0], "Hello");

        let word = by_path("note.docx");
        assert_eq!(word["kind"], "docx");
        assert_eq!(word["status"], "ok");
        let html = word["html"].as_str().unwrap();
        assert!(html.contains("<p>Hi</p>"));
        assert!(!html.contains("<script>"));
        let _ = std::fs::remove_dir_all(root);
    }
}
