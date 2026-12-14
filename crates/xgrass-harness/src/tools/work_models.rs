//! `read_work_models` tool: the chat model plus the worker routes the user
//! enabled in Settings.
//!
//! The model cannot change the settings; it only reads the routes it may hand
//! to `dispatch_task`. An empty worker list means the chat model is also the
//! only worker model, and the tool reports it that way.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::llm::ToolSchema;
use crate::tool::{Tool, ToolContext, ToolOutcome};

/// Snapshot provider the shell supplies. The tool never mutates settings.
pub trait WorkModelCatalog: Send + Sync {
    /// `{ chat, workers, fallback }`, already resolved for the model.
    fn work_models(&self) -> Value;
}

/// `read_work_models` tool.
pub struct ReadWorkModelsTool {
    catalog: Arc<dyn WorkModelCatalog>,
}

impl ReadWorkModelsTool {
    pub fn new(catalog: Arc<dyn WorkModelCatalog>) -> Self {
        Self { catalog }
    }
}

#[async_trait]
impl Tool for ReadWorkModelsTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "read_work_models",
            "List the chat model and the worker models the user enabled in Settings. Call this before dispatch_task and choose the provider/model for each task from `workers`; nothing outside that list is accepted. `fallback` is the route used when a dispatch omits provider/model. An empty `workers` list means the chat model is the only worker model.",
            json!({
                "type": "object",
                "properties": {}
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
        ToolOutcome::success(
            serde_json::to_string_pretty(&self.catalog.work_models()).unwrap_or_default(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{StdHostFs, StdHostShell};
    use std::sync::Arc;

    struct StubCatalog;

    impl WorkModelCatalog for StubCatalog {
        fn work_models(&self) -> Value {
            json!({
                "chat": { "provider": "p", "model": "chat", "name": "Chat" },
                "workers": [
                    { "provider": "p", "model": "chat", "name": "Chat" },
                    { "provider": "p", "model": "fast", "name": "Fast" }
                ],
                "fallback": { "provider": "p", "model": "fast", "name": "Fast" }
            })
        }
    }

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

    #[tokio::test]
    async fn reports_the_chat_and_worker_routes() {
        let tool = ReadWorkModelsTool::new(Arc::new(StubCatalog));
        let outcome = tool.execute(&ctx(), json!({})).await;
        assert!(outcome.error.is_none(), "{:?}", outcome.error);
        let value: Value = serde_json::from_str(outcome.content[0].as_text().unwrap()).unwrap();
        assert_eq!(value["chat"]["model"], "chat");
        assert_eq!(value["workers"].as_array().unwrap().len(), 2);
        assert_eq!(value["fallback"]["model"], "fast");
    }
}
