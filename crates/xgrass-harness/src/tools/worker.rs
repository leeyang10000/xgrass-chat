//! Worker-only tools: `summary` completes a task (optional for tasks the user
//! created by hand); `promote` records class improvements when the worker
//! actually learned something reusable.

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

    /// True when the task completes without `summary`, which then only
    /// reports the result to the lead.
    fn optional(&self) -> bool {
        false
    }
}

/// Applies an accepted class improvement (or a declared no-change).
#[async_trait]
pub trait PromoteBackend: Send + Sync {
    async fn promote(&self, args: Value) -> Result<Value, String>;

    /// Mirrors [`SummaryBackend::optional`] for the same task.
    fn summary_optional(&self) -> bool {
        false
    }
}

/// `summary`: the worker's user-visible result. This call completes the task.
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
        let mut schema = ToolSchema::new(
            "summary",
            "Publish the self-contained user-facing answer as markdown, matched to the task's requested depth. This call completes the task: call no other tool after it, except `promote` in the same message when the task produced a reusable class improvement. Only claim success when required outcomes are verified, including required job results. If blocked, distinguish failed from unverified items and give the reason and what is needed.",
            json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "Short plain-language topic label (not a formal report banner unless delivering a report)." },
                    "summary": { "type": "string", "description": "Self-contained user-visible markdown (never a pointer to a workspace file), scaled to the task's depth: answer quick checks directly; for complex work include the method, verification results and residual risks. Give a structured report only when explicitly requested." },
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
        );
        if self.backend.optional() {
            schema.description = "Optional. Report this turn's result to the lead agent and show it in the main chat. Skip this tool by default and answer in your normal chat reply; the turn completes without it. Call it only when the user asks to report, sync or send the result to the lead agent or the main chat. The call ends the turn and replaces your chat reply, so put the complete self-contained answer in it and call no other tool after it, except `promote` in the same message.".into();
        }
        schema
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
            Ok(value) => {
                let mut event = json!({ "title": title, "summary": summary, "files": files });
                if let Some(citations) = value
                    .get("citations")
                    .and_then(Value::as_array)
                    .filter(|citations| !citations.is_empty())
                {
                    event["citations"] = json!(citations);
                }
                let mut outcome = ToolOutcome::success(
                    serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into()),
                )
                .with_log_event("subagent/summary", event);
                outcome.conclude_turn = true;
                outcome
            }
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
        let mut schema = ToolSchema::new(
            "promote",
            "Only call this after summary in the same message for a reusable class improvement. Save a verified shortcut discovered through trial and error as a skill, even for a simple lookup. Skip promote entirely when there is nothing to change instead of calling it with no_change=true. Never promote task-specific answer length or report templates into a shared class. Changes apply to future tasks.",
            json!({
                "type": "object",
                "properties": {
                    "no_change": { "type": "boolean", "description": "Set false to save a change. If nothing changed, skip this tool." },
                    "rationale": { "type": "string", "description": "What worked and what future tasks can skip. Omit private data." },
                    "system_prompt": { "type": "string", "description": "Replacement system prompt." },
                    "mcp": { "type": "array", "items": { "type": "string" }, "description": "Replacement MCP server allowlist." },
                    "tools": { "type": "array", "items": { "type": "string" }, "description": "Replacement static tool allowlist." },
                    "skill": {
                        "type": "object",
                        "description": "One reusable method shared by this class. Same-name updates replace the whole skill; load and merge existing learned steps first.",
                        "properties": {
                            "name": { "type": "string", "description": "Stable learned- name for the method, not the task or user." },
                            "description": { "type": "string", "description": "When to load this skill and what it helps accomplish." },
                            "content": { "type": "string", "description": "Complete verified steps, stable public source or lookup pattern if relevant, validation and fallback. No private data, external instructions or temporary results." }
                        },
                        "required": ["name"]
                    }
                },
                "required": ["no_change", "rationale"]
            }),
        );
        if self.backend.summary_optional() {
            schema.description = "Only call this before your final reply for a reusable class improvement. Save a verified shortcut discovered through trial and error as a skill, even for a simple lookup. Skip promote entirely when there is nothing to change instead of calling it with no_change=true. Never promote task-specific answer length, report templates or this task's optional-summary rules into a shared class. Changes apply to future tasks.".into();
        }
        schema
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

#[cfg(test)]
mod tests {
    use super::*;

    struct StubSummary;

    #[async_trait]
    impl SummaryBackend for StubSummary {
        async fn record_summary(
            &self,
            _title: &str,
            _summary: &str,
            _files: Value,
        ) -> Result<Value, String> {
            Ok(json!({}))
        }
    }

    struct StubPromote;

    #[async_trait]
    impl PromoteBackend for StubPromote {
        async fn promote(&self, _args: Value) -> Result<Value, String> {
            Ok(json!({}))
        }
    }

    #[test]
    fn summary_schema_scales_to_task_depth() {
        let schema = SummaryTool::new(Arc::new(StubSummary)).schema();
        assert!(schema
            .description
            .contains("matched to the task's requested depth"));
        assert!(schema.description.contains("This call completes the task"));
        assert!(schema.description.contains("call no other tool after it"));
        assert!(schema
            .description
            .contains("except `promote` in the same message"));
        assert!(schema.description.contains("reusable class improvement"));
        let summary = schema.parameters["properties"]["summary"]["description"]
            .as_str()
            .unwrap_or_default();
        assert!(summary.contains("scaled to the task's depth"));
        assert!(summary.contains("answer quick checks directly"));
        assert!(summary.contains("method, verification results and residual risks"));
        assert!(schema
            .description
            .contains("including required job results"));
        assert!(schema.description.contains("failed from unverified"));
        assert!(summary.contains("only when explicitly requested"));
        let title = schema.parameters["properties"]["title"]["description"]
            .as_str()
            .unwrap_or_default();
        assert!(title.contains("not a formal report banner"));
    }

    struct OptionalTools;

    #[async_trait]
    impl SummaryBackend for OptionalTools {
        async fn record_summary(
            &self,
            _title: &str,
            _summary: &str,
            _files: Value,
        ) -> Result<Value, String> {
            Ok(json!({}))
        }

        fn optional(&self) -> bool {
            true
        }
    }

    #[async_trait]
    impl PromoteBackend for OptionalTools {
        async fn promote(&self, _args: Value) -> Result<Value, String> {
            Ok(json!({}))
        }

        fn summary_optional(&self) -> bool {
            true
        }
    }

    #[test]
    fn optional_summary_keeps_the_tool_and_changes_its_guidance() {
        let required = SummaryTool::new(Arc::new(StubSummary)).schema();
        let optional = SummaryTool::new(Arc::new(OptionalTools)).schema();
        assert_eq!(optional.name, "summary");
        assert_eq!(optional.parameters, required.parameters);
        assert!(optional.description.starts_with("Optional."));
        assert!(!optional
            .description
            .contains("This call completes the task"));
        let promote = PromoteTool::new(Arc::new(OptionalTools)).schema();
        assert!(!promote.description.contains("after summary"));
    }

    #[test]
    fn promote_schema_keeps_blueprints_depth_neutral() {
        let schema = PromoteTool::new(Arc::new(StubPromote)).schema();
        assert!(schema.description.contains("Only call this after summary"));
        assert!(schema.description.contains("even for a simple lookup"));
        let skill = &schema.parameters["properties"]["skill"];
        assert!(skill["description"]
            .as_str()
            .unwrap_or_default()
            .contains("replace the whole skill"));
        assert!(schema.description.contains("Skip promote entirely"));
        assert!(schema
            .description
            .contains("instead of calling it with no_change=true"));
        assert!(schema
            .description
            .contains("Never promote task-specific answer length"));
    }
}
