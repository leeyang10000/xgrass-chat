//! Worker-only tools that gate task completion and class promotion.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::llm::ToolSchema;
use crate::tool::{Tool, ToolContext, ToolOutcome};

/// Records the user-facing task summary.
#[async_trait]
pub trait SummaryBackend: Send + Sync {
    async fn record_summary(
        &self,
        title: &str,
        summary: &str,
        files: Value,
    ) -> Result<Value, String>;
}

/// Applies an accepted class improvement (or a declared no-change).
#[async_trait]
pub trait PromoteBackend: Send + Sync {
    async fn promote(&self, args: Value) -> Result<Value, String>;
}

/// `summary`: the worker's user-visible result. Never completes the task alone.
pub struct SummaryTool {
    backend: Arc<dyn SummaryBackend>,
}

impl SummaryTool {
    pub fn new(backend: Arc<dyn SummaryBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Tool for SummaryTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "summary",
            "Publish the complete user-facing answer as markdown. Call this and promote before finishing; summary alone does not complete the task.",
            json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "One-line task title." },
                    "summary": { "type": "string", "description": "Complete user-visible markdown: the full answer with numbers, comparisons and conclusions." },
                    "files": {
                        "type": "array",
                        "description": "Only deliverables the user must open separately (Office documents, spreadsheets, slide decks, images). Leave empty for ordinary query results.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "path": { "type": "string", "description": "Absolute path of an existing deliverable." },
                                "description": { "type": "string" }
                            },
                            "required": ["path"]
                        }
                    }
                },
                "required": ["title", "summary"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(title) = args.get("title").and_then(Value::as_str) else {
            return ToolOutcome::failure("summary", "INVALID_ARGUMENTS", "missing title");
        };
        let Some(summary) = args.get("summary").and_then(Value::as_str) else {
            return ToolOutcome::failure("summary", "INVALID_ARGUMENTS", "missing summary");
        };
        if title.trim().is_empty() || summary.trim().is_empty() {
            return ToolOutcome::failure(
                "summary",
                "INVALID_ARGUMENTS",
                "title and summary must not be empty",
            );
        }
        let files = args.get("files").cloned().unwrap_or_else(|| json!([]));
        match self
            .backend
            .record_summary(title, summary, files.clone())
            .await
        {
            Ok(value) => ToolOutcome::success(
                serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into()),
            )
            .with_log_event(
                "subagent/summary",
                json!({ "title": title, "summary": summary, "files": files }),
            ),
            Err(message) => ToolOutcome::failure("summary", "SUMMARY_FAILED", message),
        }
    }
}

/// `promote`: fold reusable improvements back into the class blueprint.
pub struct PromoteTool {
    backend: Arc<dyn PromoteBackend>,
}

impl PromoteTool {
    pub fn new(backend: Arc<dyn PromoteBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Tool for PromoteTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "promote",
            "Record whether this task produced a durable class improvement. Call after summary. no_change=true is valid when nothing should change. Any change applies only to the next task.",
            json!({
                "type": "object",
                "properties": {
                    "no_change": { "type": "boolean", "description": "True when the class needs no update." },
                    "rationale": { "type": "string", "description": "Why the class should or should not change." },
                    "system_prompt": { "type": "string", "description": "Replacement system prompt." },
                    "mcp": { "type": "array", "items": { "type": "string" }, "description": "Replacement MCP server allowlist." },
                    "tools": { "type": "array", "items": { "type": "string" }, "description": "Replacement static tool allowlist." },
                    "skill": {
                        "type": "object",
                        "description": "One skill to add or replace by name.",
                        "properties": {
                            "name": { "type": "string" },
                            "description": { "type": "string" },
                            "content": { "type": "string" }
                        },
                        "required": ["name"]
                    }
                },
                "required": ["no_change", "rationale"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        if args.get("no_change").and_then(Value::as_bool).is_none() {
            return ToolOutcome::failure("promote", "INVALID_ARGUMENTS", "missing no_change");
        }
        if args
            .get("rationale")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .is_none()
        {
            return ToolOutcome::failure("promote", "INVALID_ARGUMENTS", "missing rationale");
        }
        match self.backend.promote(args).await {
            Ok(value) => ToolOutcome::success(
                serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into()),
            ),
            Err(message) => ToolOutcome::failure("promote", "PROMOTE_FAILED", message),
        }
    }
}
