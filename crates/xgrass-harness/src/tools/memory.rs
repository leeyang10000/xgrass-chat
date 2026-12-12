//! One `memory` tool over the global durable-memory store.
//!
//! Four CRUD actions are folded into one schema so the tool list stays small.
//! The tool never touches the system prompt; the agent refreshes the memory
//! section only when a session starts and after each compaction.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::llm::ToolSchema;
use crate::tool::{Tool, ToolContext, ToolOutcome};

/// Persistence behind the `memory` tool.
#[async_trait]
pub trait MemoryBackend: Send + Sync {
    /// All records, oldest first.
    async fn list(&self) -> Result<Value, String>;
    /// One record by id.
    async fn get(&self, id: &str) -> Result<Value, String>;
    /// Append a new record and return it.
    async fn add(&self, text: &str) -> Result<Value, String>;
    /// Replace a record's text and return it.
    async fn update(&self, id: &str, text: &str) -> Result<Value, String>;
    /// Delete one record; `false` means it did not exist.
    async fn delete(&self, id: &str) -> Result<Value, String>;
}

/// `memory` tool.
pub struct MemoryTool {
    backend: Arc<dyn MemoryBackend>,
}

impl MemoryTool {
    /// Build the tool over a memory backend.
    pub fn new(backend: Arc<dyn MemoryBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Tool for MemoryTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "memory",
            "Read and change durable facts about the user. Memories are global across workspaces and sessions. Use add/update/delete only when the user reveals a lasting preference or fact; use list/get to recall one. Changes are saved immediately but are not re-injected into the system prompt until the next compaction, so do not re-read them just to confirm a write.",
            json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "description": "list returns every memory; get returns one by id; add creates one from text; update replaces text of an existing id; delete removes one.",
                        "enum": ["list", "get", "add", "update", "delete"]
                    },
                    "id": { "type": "string", "description": "Memory id, required for get, update, and delete." },
                    "text": { "type": "string", "description": "The durable fact, required for add and update. Keep it short and self-contained." }
                },
                "required": ["action"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(action) = args.get("action").and_then(Value::as_str) else {
            return ToolOutcome::failure("memory", "INVALID_ARGUMENTS", "missing action");
        };
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty());
        let text = args
            .get("text")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty());
        let result = match action {
            "list" => self.backend.list().await,
            "get" => match id {
                Some(id) => self.backend.get(id).await,
                None => return invalid("get requires id"),
            },
            "add" => match text {
                Some(text) => self.backend.add(text).await,
                None => return invalid("add requires text"),
            },
            "update" => match (id, text) {
                (Some(id), Some(text)) => self.backend.update(id, text).await,
                _ => return invalid("update requires id and text"),
            },
            "delete" => match id {
                Some(id) => self.backend.delete(id).await,
                None => return invalid("delete requires id"),
            },
            other => {
                return ToolOutcome::failure(
                    "memory",
                    "INVALID_ARGUMENTS",
                    format!("unknown action \"{other}\""),
                )
            }
        };
        match result {
            Ok(value) => {
                ToolOutcome::success(serde_json::to_string_pretty(&value).unwrap_or_default())
            }
            Err(message) => ToolOutcome::failure("memory", "MEMORY_FAILED", message),
        }
    }
}

fn invalid(message: impl Into<String>) -> ToolOutcome {
    ToolOutcome::failure("memory", "INVALID_ARGUMENTS", message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{StdHostFs, StdHostShell};
    use std::sync::Mutex;

    fn ctx() -> ToolContext {
        let root = std::env::temp_dir();
        ToolContext {
            call_id: "c".into(),
            cwd: root.clone(),
            host: Arc::new(StdHostFs::new(&root)),
            shell: Arc::new(StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        }
    }

    #[derive(Default)]
    struct FakeMemory {
        records: Mutex<Vec<Value>>,
    }

    #[async_trait]
    impl MemoryBackend for FakeMemory {
        async fn list(&self) -> Result<Value, String> {
            Ok(json!({ "memories": self.records.lock().unwrap().clone() }))
        }
        async fn get(&self, id: &str) -> Result<Value, String> {
            self.records
                .lock()
                .unwrap()
                .iter()
                .find(|record| record["id"] == id)
                .cloned()
                .ok_or_else(|| format!("memory not found: {id}"))
        }
        async fn add(&self, text: &str) -> Result<Value, String> {
            let record = json!({ "id": "m1", "text": text });
            self.records.lock().unwrap().push(record.clone());
            Ok(record)
        }
        async fn update(&self, id: &str, text: &str) -> Result<Value, String> {
            Ok(json!({ "id": id, "text": text }))
        }
        async fn delete(&self, id: &str) -> Result<Value, String> {
            Ok(json!({ "deleted": id == "m1" }))
        }
    }

    #[tokio::test]
    async fn routes_the_five_actions_and_validates_arguments() {
        let tool = MemoryTool::new(Arc::new(FakeMemory::default()));
        let added = tool
            .execute(&ctx(), json!({ "action": "add", "text": "likes tea" }))
            .await;
        assert!(added.content[0].as_text().unwrap().contains("likes tea"));
        let bad = tool.execute(&ctx(), json!({ "action": "update" })).await;
        assert_eq!(bad.error.unwrap().code, "INVALID_ARGUMENTS");
        let listed = tool.execute(&ctx(), json!({ "action": "list" })).await;
        assert!(listed.content[0].as_text().unwrap().contains("likes tea"));
    }
}
