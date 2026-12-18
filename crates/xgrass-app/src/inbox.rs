//! Persistent app-to-lead message queue.
//!
//! Pending messages live in a SQLite WAL database (`release_root/.inbox.db`)
//! until core drains them into a lead turn. History cards are a separate
//! persistence path (`assistant.appMessages`); this store is only the waiting
//! room. `AppInbox` stays separate from the chat service's `MainPool`.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use rusqlite::{params, Connection};
use tracing::warn;

use crate::error::{codes, AppError};
use crate::types::AppMessageRecord;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS app_inbox (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    payload TEXT NOT NULL
);
";

pub struct AppInbox {
    path: PathBuf,
    conn: Mutex<Connection>,
}

impl AppInbox {
    /// Open (or create) the WAL-backed inbox at `path`.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, AppError> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| AppError::io(format!("create {}", parent.display()), error))?;
        }
        let conn = Connection::open(&path)
            .map_err(|error| AppError::io(format!("open inbox {}", path.display()), error))?;
        configure_connection(&conn, &path)?;
        Ok(Self {
            path,
            conn: Mutex::new(conn),
        })
    }

    /// In-memory inbox used by unit tests that do not need restart semantics.
    pub fn memory() -> Result<Self, AppError> {
        let conn = Connection::open_in_memory()
            .map_err(|error| AppError::io("open in-memory inbox", error))?;
        configure_connection(&conn, Path::new(":memory:"))?;
        Ok(Self {
            path: PathBuf::from(":memory:"),
            conn: Mutex::new(conn),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn push(&self, record: AppMessageRecord) -> Result<(), AppError> {
        let payload = serde_json::to_string(&record).map_err(|error| {
            AppError::new(codes::IO, format!("serialize inbox message: {error}"))
        })?;
        let conn = self.conn.lock().expect("app inbox lock");
        conn.execute(
            "INSERT INTO app_inbox (id, payload) VALUES (?1, ?2)",
            params![record.id, payload],
        )
        .map_err(|error| AppError::io("enqueue inbox message", error))?;
        Ok(())
    }

    /// Take every queued message in arrival order and delete them. Core turns
    /// the batch into one assistant row and one lead wake-up.
    pub fn drain(&self) -> Result<Vec<AppMessageRecord>, AppError> {
        let mut conn = self.conn.lock().expect("app inbox lock");
        let tx = conn
            .transaction()
            .map_err(|error| AppError::io("begin inbox drain", error))?;
        let records = {
            let mut stmt = tx
                .prepare("SELECT payload FROM app_inbox ORDER BY seq ASC")
                .map_err(|error| AppError::io("read inbox", error))?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|error| AppError::io("read inbox rows", error))?;
            let mut records = Vec::new();
            for row in rows {
                let payload = row.map_err(|error| AppError::io("read inbox payload", error))?;
                let record: AppMessageRecord = serde_json::from_str(&payload).map_err(|error| {
                    AppError::new(codes::IO, format!("parse inbox message: {error}"))
                })?;
                records.push(record);
            }
            records
        };
        tx.execute("DELETE FROM app_inbox", [])
            .map_err(|error| AppError::io("clear drained inbox", error))?;
        tx.commit()
            .map_err(|error| AppError::io("commit inbox drain", error))?;
        Ok(records)
    }

    pub fn len(&self) -> usize {
        self.conn
            .lock()
            .expect("app inbox lock")
            .query_row("SELECT COUNT(*) FROM app_inbox", [], |row| {
                row.get::<_, i64>(0)
            })
            .ok()
            .and_then(|count| usize::try_from(count).ok())
            .unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn clear(&self) -> Result<(), AppError> {
        self.conn
            .lock()
            .expect("app inbox lock")
            .execute("DELETE FROM app_inbox", [])
            .map_err(|error| AppError::io("clear inbox", error))?;
        Ok(())
    }
}

fn configure_connection(conn: &Connection, path: &Path) -> Result<(), AppError> {
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(|error| AppError::io(format!("configure inbox {}", path.display()), error))?;
    conn.execute_batch("PRAGMA temp_store=MEMORY; PRAGMA foreign_keys=ON;")
        .map_err(|error| AppError::io(format!("configure inbox {}", path.display()), error))?;
    configure_journal(conn, path)?;
    conn.execute_batch(SCHEMA)
        .map_err(|error| AppError::io(format!("create inbox schema {}", path.display()), error))?;
    Ok(())
}

/// Prefer WAL so a gateway POST and a lead drain can overlap. Fall back the
/// same way the main `xgrass.db` does when this profile cannot create `-wal`
/// sidecars.
fn configure_journal(conn: &Connection, path: &Path) -> Result<(), AppError> {
    match conn.execute_batch("PRAGMA journal_mode=WAL;") {
        Ok(()) => Ok(()),
        Err(error) => {
            warn!(
                path = %path.display(),
                "inbox WAL journal unavailable ({error}); trying DELETE"
            );
            match conn.execute_batch("PRAGMA journal_mode=DELETE;") {
                Ok(()) => Ok(()),
                Err(delete_error) => {
                    warn!(
                        path = %path.display(),
                        "inbox DELETE journal unavailable ({delete_error}); using MEMORY"
                    );
                    conn.execute_batch("PRAGMA journal_mode=MEMORY;")
                        .map_err(|error| {
                            AppError::io(format!("configure inbox {}", path.display()), error)
                        })
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::AppChannel;
    use serde_json::json;

    fn record(id: &str) -> AppMessageRecord {
        AppMessageRecord {
            id: id.into(),
            app_key: "release:demo".into(),
            app_id: "demo".into(),
            app_name: "Demo".into(),
            app_icon: None,
            app_channel: AppChannel::Release,
            app_task_id: None,
            text: format!("hello {id}"),
            markdown: None,
            metadata: Some(json!({ "n": 1 })),
            timestamp: 1,
        }
    }

    fn temp_db(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xgrass-inbox-{}-{}-{}",
            label,
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("inbox.db")
    }

    #[test]
    fn drain_returns_every_message_once_in_order() {
        let inbox = AppInbox::memory().unwrap();
        inbox.push(record("a")).unwrap();
        inbox.push(record("b")).unwrap();
        assert_eq!(inbox.len(), 2);
        let drained = inbox.drain().unwrap();
        let ids: Vec<&str> = drained.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["a", "b"]);
        assert!(inbox.is_empty());
        assert!(inbox.drain().unwrap().is_empty());
    }

    #[test]
    fn pending_messages_survive_a_restart() {
        let path = temp_db("restart");
        let first = AppInbox::open(&path).unwrap();
        first.push(record("kept-on-restart")).unwrap();
        assert_eq!(first.len(), 1);
        drop(first);

        let restarted = AppInbox::open(&path).unwrap();
        assert_eq!(restarted.len(), 1);
        let drained = restarted.drain().unwrap();
        assert_eq!(drained[0].id, "kept-on-restart");
        assert!(restarted.is_empty());
        drop(restarted);

        let after_drain = AppInbox::open(&path).unwrap();
        assert!(after_drain.is_empty());
        let _ = std::fs::remove_file(&path);
        if let Some(parent) = path.parent() {
            let _ = std::fs::remove_dir_all(parent);
        }
    }
}
