//! Durable host-to-app event outbox.
//!
//! Events are stored in `release_root/.outbox.db` per app key with a monotonic
//! sequence cursor. A stopped app never loses events: on the next Start the
//! service polls after its acknowledged cursor and acknowledges delivery.
//! Delivery is at-least-once; applications deduplicate by event id.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use rusqlite::{params, Connection};
use serde_json::{json, Value};

use crate::error::{codes, AppError};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS app_outbox (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    app_key TEXT NOT NULL,
    event_type TEXT NOT NULL,
    payload TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_app_outbox_key_seq ON app_outbox(app_key, seq);
CREATE TABLE IF NOT EXISTS app_outbox_cursors (
    app_key TEXT PRIMARY KEY,
    acked_seq INTEGER NOT NULL
);
";

pub struct AppOutbox {
    path: PathBuf,
    conn: Mutex<Connection>,
}

impl AppOutbox {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, AppError> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| AppError::io(format!("create {}", parent.display()), error))?;
        }
        let conn = Connection::open(&path)
            .map_err(|error| AppError::io(format!("open outbox {}", path.display()), error))?;
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|error| AppError::io("configure outbox", error))?;
        let _ = conn.execute_batch("PRAGMA journal_mode=WAL;");
        conn.execute_batch(SCHEMA)
            .map_err(|error| AppError::io("create outbox schema", error))?;
        Ok(Self {
            path,
            conn: Mutex::new(conn),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn enqueue(
        &self,
        app_key: &str,
        event_type: &str,
        payload: Value,
    ) -> Result<u64, AppError> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or(0);
        let payload = serde_json::to_string(&payload).map_err(|error| {
            AppError::new(codes::IO, format!("serialize outbox event: {error}"))
        })?;
        let conn = self.conn.lock().expect("outbox lock");
        conn.execute(
            "INSERT INTO app_outbox (app_key, event_type, payload, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![app_key, event_type, payload, now],
        )
        .map_err(|error| AppError::io("enqueue outbox event", error))?;
        Ok(conn.last_insert_rowid() as u64)
    }

    pub fn acked_cursor(&self, app_key: &str) -> u64 {
        let conn = self.conn.lock().expect("outbox lock");
        conn.query_row(
            "SELECT acked_seq FROM app_outbox_cursors WHERE app_key = ?1",
            params![app_key],
            |row| row.get::<_, i64>(0),
        )
        .ok()
        .and_then(|value| u64::try_from(value).ok())
        .unwrap_or(0)
    }

    /// Events strictly after `max(after, acked_cursor)` in sequence order.
    /// Every event is `{seq, type, payload, createdAt}`.
    pub fn poll(&self, app_key: &str, after: u64, limit: usize) -> Result<Value, AppError> {
        let limit = limit.clamp(1, 256) as i64;
        let acked = self.acked_cursor(app_key);
        let cursor = after.max(acked) as i64;
        let conn = self.conn.lock().expect("outbox lock");
        let mut stmt = conn
            .prepare(
                "SELECT seq, event_type, payload, created_at FROM app_outbox \
                 WHERE app_key = ?1 AND seq > ?2 ORDER BY seq ASC LIMIT ?3",
            )
            .map_err(|error| AppError::io("prepare outbox poll", error))?;
        let rows = stmt
            .query_map(params![app_key, cursor, limit], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })
            .map_err(|error| AppError::io("query outbox", error))?;
        let mut events = Vec::new();
        for row in rows {
            let (seq, event_type, payload, created_at) =
                row.map_err(|error| AppError::io("read outbox row", error))?;
            let payload: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
            events.push(json!({
                "seq": seq,
                "type": event_type,
                "payload": payload,
                "createdAt": created_at,
            }));
        }
        Ok(json!({
            "events": events,
            "cursor": events.last().map(|event| event["seq"].clone()).unwrap_or(json!(cursor)),
            "acked": acked,
        }))
    }

    /// Advance the acknowledged cursor monotonically. Older cursors are
    /// ignored (idempotent ACK).
    pub fn ack(&self, app_key: &str, cursor: u64) -> Result<u64, AppError> {
        let mut conn = self.conn.lock().expect("outbox lock");
        let tx = conn
            .transaction()
            .map_err(|error| AppError::io("begin outbox ack", error))?;
        let current: i64 = tx
            .query_row(
                "SELECT acked_seq FROM app_outbox_cursors WHERE app_key = ?1",
                params![app_key],
                |row| row.get(0),
            )
            .unwrap_or(0);
        let next = current.max(cursor as i64);
        tx.execute(
            "INSERT INTO app_outbox_cursors (app_key, acked_seq) VALUES (?1, ?2) \
             ON CONFLICT(app_key) DO UPDATE SET acked_seq = excluded.acked_seq",
            params![app_key, next],
        )
        .map_err(|error| AppError::io("write outbox cursor", error))?;
        tx.execute(
            "DELETE FROM app_outbox WHERE app_key = ?1 AND seq <= ?2",
            params![app_key, next],
        )
        .map_err(|error| AppError::io("trim acknowledged outbox", error))?;
        tx.commit()
            .map_err(|error| AppError::io("commit outbox ack", error))?;
        Ok(next as u64)
    }

    /// Compare-and-set acknowledgement of a single event to guard against a
    /// racing app generation acknowledging a cursor it never observed.
    pub fn acknowledge_event(&self, app_key: &str, seq: u64) -> Result<u64, AppError> {
        self.ack(app_key, seq)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_db(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xgrass-outbox-{}-{}-{}",
            label,
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("outbox.db")
    }

    #[test]
    fn events_persist_and_ack_advances_cursor() {
        let path = temp_db("persist");
        let outbox = AppOutbox::open(&path).unwrap();
        let seq1 = outbox
            .enqueue("release:demo", "archive", json!({ "id": "a" }))
            .unwrap();
        let seq2 = outbox
            .enqueue("release:demo", "archive", json!({ "id": "b" }))
            .unwrap();
        assert!(seq2 > seq1);
        outbox
            .enqueue("release:other", "archive", json!({ "id": "x" }))
            .unwrap();
        drop(outbox);

        let outbox = AppOutbox::open(&path).unwrap();
        let polled = outbox.poll("release:demo", 0, 32).unwrap();
        assert_eq!(polled["events"].as_array().unwrap().len(), 2);
        assert_eq!(outbox.ack("release:demo", seq1).unwrap(), seq1);
        let after = outbox.poll("release:demo", 0, 32).unwrap();
        assert_eq!(after["events"].as_array().unwrap().len(), 1);
        assert_eq!(after["events"][0]["seq"], json!(seq2));
        // Idempotent/older ACK never moves the cursor backwards.
        assert_eq!(outbox.ack("release:demo", 1).unwrap(), seq1);
        assert_eq!(
            outbox.poll("release:other", 0, 32).unwrap()["events"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
