//! Global durable memories, stored in `xgrass.db`.
//!
//! One shared store for every workspace and session. The model changes records
//! only through the `memory` tool; the system prompt reads a snapshot at a new
//! session's first step and after each compaction.

use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use xgrass_harness::memory::MemorySnapshot;
use xgrass_harness::tools::memory::MemoryBackend;

use crate::db::Db;

/// One durable fact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRecord {
    pub id: String,
    pub text: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone)]
pub struct MemoryStore {
    db: Db,
    records: Arc<RwLock<Vec<MemoryRecord>>>,
}

impl MemoryStore {
    pub fn load(db: &Db) -> Result<Self, String> {
        Ok(Self {
            db: db.clone(),
            records: Arc::new(RwLock::new(db.load_memories())),
        })
    }

    pub fn list(&self) -> Vec<MemoryRecord> {
        self.records.read().expect("memories lock").clone()
    }

    pub fn get(&self, id: &str) -> Option<MemoryRecord> {
        self.records
            .read()
            .expect("memories lock")
            .iter()
            .find(|record| record.id == id)
            .cloned()
    }

    pub fn add(&self, text: &str) -> Result<MemoryRecord, String> {
        let text = validate_text(text)?;
        let now = Utc::now().timestamp_millis();
        let record = MemoryRecord {
            id: Uuid::new_v4().to_string(),
            text,
            created_at: now,
            updated_at: now,
        };
        self.records
            .write()
            .expect("memories lock")
            .push(record.clone());
        self.save()?;
        Ok(record)
    }

    pub fn update(&self, id: &str, text: &str) -> Result<MemoryRecord, String> {
        let text = validate_text(text)?;
        let mut records = self.records.write().expect("memories lock");
        let record = records
            .iter_mut()
            .find(|record| record.id == id)
            .ok_or_else(|| format!("memory not found: {id}"))?;
        record.text = text;
        record.updated_at = Utc::now().timestamp_millis();
        let copy = record.clone();
        drop(records);
        self.save()?;
        Ok(copy)
    }

    pub fn delete(&self, id: &str) -> Result<bool, String> {
        let mut records = self.records.write().expect("memories lock");
        let before = records.len();
        records.retain(|record| record.id != id);
        let removed = records.len() != before;
        drop(records);
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    /// Markdown section appended to the system prompt.
    pub fn system_section(&self) -> String {
        let records = self.list();
        if records.is_empty() {
            return String::new();
        }
        let mut section = String::from(
            "## Memories\nDurable facts about the user. Use the memory tool to change them; this section refreshes only after context compaction.",
        );
        for record in records {
            section.push_str(&format!("\n\n- {}: {}", record.id, record.text));
        }
        section
    }

    fn save(&self) -> Result<(), String> {
        let records = self.records.read().expect("memories lock").clone();
        self.db.save_memories(&records)
    }
}

impl MemorySnapshot for MemoryStore {
    fn system_section(&self) -> String {
        MemoryStore::system_section(self)
    }
}

#[async_trait]
impl MemoryBackend for MemoryStore {
    async fn list(&self) -> Result<Value, String> {
        Ok(json!({ "memories": MemoryStore::list(self) }))
    }

    async fn get(&self, id: &str) -> Result<Value, String> {
        self.get(id)
            .map(|record| serde_json::to_value(record).unwrap_or(Value::Null))
            .ok_or_else(|| format!("memory not found: {id}"))
    }

    async fn add(&self, text: &str) -> Result<Value, String> {
        let record = MemoryStore::add(self, text)?;
        Ok(serde_json::to_value(record).unwrap_or(Value::Null))
    }

    async fn update(&self, id: &str, text: &str) -> Result<Value, String> {
        let record = MemoryStore::update(self, id, text)?;
        Ok(serde_json::to_value(record).unwrap_or(Value::Null))
    }

    async fn delete(&self, id: &str) -> Result<Value, String> {
        let removed = MemoryStore::delete(self, id)?;
        Ok(json!({ "deleted": removed }))
    }
}

fn validate_text(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("memory text must not be empty".into());
    }
    Ok(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("xgrass-memory-{}", Uuid::new_v4()))
    }

    #[test]
    fn crud_round_trips_through_sqlite() {
        let dir = temp_dir();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        let store = MemoryStore::load(&db).unwrap();
        assert!(store.system_section().is_empty());

        let record = store.add("prefers concise answers").unwrap();
        assert_eq!(store.list().len(), 1);
        assert!(store.system_section().contains("prefers concise answers"));
        assert!(store.system_section().contains("## Memories"));

        let reloaded = MemoryStore::load(&db).unwrap();
        assert_eq!(
            reloaded.get(&record.id).unwrap().text,
            "prefers concise answers"
        );

        let updated = reloaded
            .update(&record.id, "prefers short answers")
            .unwrap();
        assert_eq!(updated.text, "prefers short answers");
        assert!(updated.updated_at >= updated.created_at);

        assert!(reloaded.delete(&record.id).unwrap());
        assert!(reloaded.list().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_text_is_rejected() {
        let dir = temp_dir();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        let store = MemoryStore::load(&db).unwrap();
        assert!(store.add("  ").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
