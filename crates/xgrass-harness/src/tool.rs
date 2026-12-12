//! Tool pipeline: parse → pre-execute gate → execute → post-execute.
//!
//! Model-visible schemas never include execution details; the pipeline is the
//! only place that sees parsed arguments and internal failure identity.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::host::{HostFs, HostShell};
use crate::llm::{codes, ContentBlock, LlmError, Message, MessageSource, ToolSchema};

/// Internal failure identity plus an optional user-facing reason.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolErrorInfo {
    pub name: String,
    pub code: String,
    pub reason: Option<String>,
}

impl ToolErrorInfo {
    /// Build a failure identity.
    pub fn new(name: impl Into<String>, code: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            code: code.into(),
            reason: None,
        }
    }

    /// Attach a user-facing reason.
    pub fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }
}

/// One completed tool invocation.
#[derive(Clone, Debug)]
pub struct ToolOutcome {
    /// Model-facing blocks.
    pub content: Vec<ContentBlock>,
    /// Whether the invocation failed.
    pub is_error: bool,
    /// Internal failure identity (only when `is_error`).
    pub error: Option<ToolErrorInfo>,
    /// Tool-private presentation payload, stored in `tool/result.meta`.
    pub meta: Option<Value>,
    /// Extra user-role context to inject at the next step.
    pub additional_context: Option<Message>,
    /// Ask the loop to end the current turn without another model call.
    pub conclude_turn: bool,
    /// Log-only session events (`kind`, `data`) the tool wants appended after
    /// its `tool/result` record, e.g. `todo/write`.
    pub log_events: Vec<(String, Value)>,
}

impl ToolOutcome {
    /// A successful text result.
    pub fn success(text: impl Into<String>) -> Self {
        Self {
            content: vec![ContentBlock::text(text)],
            is_error: false,
            error: None,
            meta: None,
            additional_context: None,
            conclude_turn: false,
            log_events: Vec::new(),
        }
    }

    /// A successful result from arbitrary blocks.
    pub fn blocks(content: Vec<ContentBlock>) -> Self {
        Self {
            content,
            is_error: false,
            error: None,
            meta: None,
            additional_context: None,
            conclude_turn: false,
            log_events: Vec::new(),
        }
    }

    /// A structured failure.
    pub fn failure(tool: &str, code: impl Into<String>, message: impl Into<String>) -> Self {
        let code = code.into();
        let message = message.into();
        Self {
            content: vec![ContentBlock::text(message.clone())],
            is_error: true,
            error: Some(ToolErrorInfo::new(tool, code).with_reason(message)),
            meta: None,
            additional_context: None,
            conclude_turn: false,
            log_events: Vec::new(),
        }
    }

    /// Attach presentation metadata.
    pub fn with_meta(mut self, meta: Value) -> Self {
        self.meta = Some(meta);
        self
    }

    /// Attach extra context for the next step.
    pub fn with_context(mut self, message: Message) -> Self {
        self.additional_context = Some(message);
        self
    }

    /// Attach a log-only session event to append after the tool result.
    pub fn with_log_event(mut self, kind: impl Into<String>, data: Value) -> Self {
        self.log_events.push((kind.into(), data));
        self
    }
}

/// One parsed tool call entering the pipeline.
#[derive(Clone, Debug)]
pub struct ToolCallRequest {
    pub id: String,
    pub name: String,
    /// Raw JSON string exactly as the model produced it.
    pub arguments: String,
}

/// Execution context shared by every tool.
#[derive(Clone)]
pub struct ToolContext {
    /// Provider call id.
    pub call_id: String,
    /// Session working directory.
    pub cwd: PathBuf,
    /// Filesystem seam.
    pub host: Arc<dyn HostFs>,
    /// Shell seam.
    pub shell: Arc<dyn HostShell>,
    /// Request cancellation.
    pub cancel: Option<tokio_util::sync::CancellationToken>,
    /// Whether plan mode currently rejects mutating tools.
    pub plan_mode: bool,
}

/// A callable tool.
#[async_trait]
pub trait Tool: Send + Sync {
    /// Model-visible schema.
    fn schema(&self) -> ToolSchema;

    /// Execute one call with parsed arguments.
    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome;
}

/// A gate that can inspect or rewrite parsed arguments before execution and
/// observe outcomes after. Returning `Err` short-circuits with that outcome.
#[async_trait]
pub trait ToolGate: Send + Sync {
    /// Pre-execute step. `arguments` may be rewritten (for example, to strip
    /// `sandbox_permissions` before the tool sees it).
    async fn before(
        &self,
        _ctx: &ToolContext,
        _call: &ToolCallRequest,
        _arguments: &mut Value,
    ) -> Result<(), ToolOutcome> {
        Ok(())
    }

    /// Post-execute step.
    async fn after(
        &self,
        _ctx: &ToolContext,
        _call: &ToolCallRequest,
        outcome: ToolOutcome,
    ) -> ToolOutcome {
        outcome
    }
}

/// A source of tools whose membership can change during a session.
pub trait DynamicTools: Send + Sync {
    /// Current tools contributed by this source.
    fn tools(&self) -> Vec<Arc<dyn Tool>>;
}

/// Registry + gate chain.
#[derive(Default)]
pub struct ToolPipeline {
    tools: BTreeMap<String, Arc<dyn Tool>>,
    dynamic: Vec<Arc<dyn DynamicTools>>,
    gates: Vec<Arc<dyn ToolGate>>,
}

impl ToolPipeline {
    /// Empty pipeline.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register one tool by its schema name.
    pub fn register(&mut self, tool: Arc<dyn Tool>) {
        self.tools.insert(tool.schema().name, tool);
    }

    /// Add a gate to the chain.
    pub fn add_gate(&mut self, gate: Arc<dyn ToolGate>) {
        self.gates.push(gate);
    }

    /// Add a dynamic tool source.
    pub fn add_dynamic(&mut self, source: Arc<dyn DynamicTools>) {
        self.dynamic.push(source);
    }

    /// Drop static tools whose names are not in `names`. Dynamic sources are
    /// filtered separately; this is how a class tool allowlist is enforced
    /// before the schema list is built.
    pub fn retain_static(&mut self, names: &std::collections::BTreeSet<String>) {
        self.tools.retain(|name, _| names.contains(name));
    }

    /// Static tool names in the pipeline, sorted.
    pub fn static_names(&self) -> std::collections::BTreeSet<String> {
        self.tools.keys().cloned().collect()
    }

    /// Whether a tool with this name is registered (static or dynamic).
    pub fn has(&self, name: &str) -> bool {
        self.tools.contains_key(name)
            || self
                .dynamic
                .iter()
                .any(|source| source.tools().iter().any(|tool| tool.schema().name == name))
    }

    /// Schema of every registered tool, sorted by name.
    pub fn schemas(&self) -> Vec<ToolSchema> {
        let mut schemas: BTreeMap<String, ToolSchema> = self
            .tools
            .values()
            .map(|tool| {
                let schema = tool.schema();
                (schema.name.clone(), schema)
            })
            .collect();
        for source in &self.dynamic {
            for tool in source.tools() {
                let schema = tool.schema();
                schemas.entry(schema.name.clone()).or_insert(schema);
            }
        }
        schemas.into_values().collect()
    }

    /// Execute one call through the full pipeline.
    pub async fn execute(&self, ctx: &ToolContext, call: &ToolCallRequest) -> ToolOutcome {
        let tool = self.tools.get(&call.name).cloned().or_else(|| {
            self.dynamic
                .iter()
                .flat_map(|source| source.tools())
                .find(|tool| tool.schema().name == call.name)
        });
        let Some(tool) = tool else {
            return ToolOutcome::failure(
                &call.name,
                codes::UNKNOWN_TOOL,
                format!("unknown tool \"{}\"", call.name),
            );
        };
        let mut arguments = match parse_arguments(&call.arguments) {
            Ok(arguments) => arguments,
            Err(message) => {
                return ToolOutcome::failure(&call.name, codes::INVALID_TOOL_ARGUMENTS, message)
            }
        };
        for gate in &self.gates {
            if let Err(outcome) = gate.before(ctx, call, &mut arguments).await {
                return outcome;
            }
        }
        let mut outcome = tool.execute(ctx, arguments).await;
        for gate in self.gates.iter().rev() {
            outcome = gate.after(ctx, call, outcome).await;
        }
        outcome
    }
}

fn parse_arguments(raw: &str) -> Result<Value, String> {
    if raw.trim().is_empty() {
        return Ok(serde_json::json!({}));
    }
    serde_json::from_str(raw).map_err(|error| format!("tool arguments are not valid JSON: {error}"))
}

/// Convert a tool outcome into the model-facing tool result message.
pub fn tool_result_message(call_id: &str, outcome: &ToolOutcome) -> Message {
    let mut message = Message::tool_result(call_id, outcome.content.clone(), outcome.is_error);
    if let Message::Tool { source, .. } = &mut message {
        let _ = source;
    }
    message
}

/// Convert a tool outcome into a `tool/result` event payload.
pub fn tool_result_event_data(turn: u64, step: u64, call_id: &str, outcome: &ToolOutcome) -> Value {
    let message = tool_result_message(call_id, outcome);
    let mut data = serde_json::json!({
        "turn": turn,
        "step": step,
        "message": message,
    });
    let object = data.as_object_mut().expect("object");
    if let Some(error) = &outcome.error {
        let mut error_value = serde_json::json!({ "name": error.name, "code": error.code });
        if let Some(reason) = &error.reason {
            error_value["reason"] = Value::String(reason.clone());
        }
        object.insert("error".into(), error_value);
    }
    if let Some(meta) = &outcome.meta {
        object.insert("meta".into(), meta.clone());
    }
    data
}

/// Build an injected context message for an extra-context outcome.
pub fn context_message(kind: &str, summary: &str, text: &str) -> Message {
    Message::injected(
        MessageSource::notice(kind, summary),
        vec![ContentBlock::text(text)],
    )
}

impl From<LlmError> for ToolOutcome {
    fn from(error: LlmError) -> Self {
        ToolOutcome::failure("tool", error.failure.code, error.failure.message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{StdHostFs, StdHostShell};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct EchoTool {
        calls: Arc<AtomicUsize>,
    }

    #[async_trait]
    impl Tool for EchoTool {
        fn schema(&self) -> ToolSchema {
            ToolSchema::new(
                "echo",
                "Echo a value",
                serde_json::json!({
                    "type": "object",
                    "properties": { "value": { "type": "string" } },
                    "required": ["value"]
                }),
            )
        }

        async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
            self.calls.fetch_add(1, Ordering::SeqCst);
            ToolOutcome::success(args["value"].as_str().unwrap_or_default())
        }
    }

    struct DenyGate;

    #[async_trait]
    impl ToolGate for DenyGate {
        async fn before(
            &self,
            _ctx: &ToolContext,
            call: &ToolCallRequest,
            _arguments: &mut Value,
        ) -> Result<(), ToolOutcome> {
            Err(ToolOutcome::failure(
                &call.name,
                codes::TOOL_DENIED,
                "denied by gate",
            ))
        }
    }

    fn context(root: &std::path::Path) -> ToolContext {
        ToolContext {
            call_id: "c1".into(),
            cwd: root.to_path_buf(),
            host: Arc::new(StdHostFs::new(root)),
            shell: Arc::new(StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        }
    }

    #[tokio::test]
    async fn unknown_tools_and_bad_arguments_fail_structurally() {
        let root = std::env::temp_dir();
        let pipeline = ToolPipeline::new();
        let ctx = context(&root);
        let outcome = pipeline
            .execute(
                &ctx,
                &ToolCallRequest {
                    id: "c1".into(),
                    name: "nope".into(),
                    arguments: "{}".into(),
                },
            )
            .await;
        assert!(outcome.is_error);
        assert_eq!(outcome.error.unwrap().code, codes::UNKNOWN_TOOL);

        let mut pipeline = ToolPipeline::new();
        pipeline.register(Arc::new(EchoTool {
            calls: Arc::new(AtomicUsize::new(0)),
        }));
        let outcome = pipeline
            .execute(
                &ctx,
                &ToolCallRequest {
                    id: "c1".into(),
                    name: "echo".into(),
                    arguments: "{not json".into(),
                },
            )
            .await;
        assert_eq!(outcome.error.unwrap().code, codes::INVALID_TOOL_ARGUMENTS);
    }

    #[tokio::test]
    async fn gates_can_deny_before_the_tool_runs() {
        let root = std::env::temp_dir();
        let calls = Arc::new(AtomicUsize::new(0));
        let mut pipeline = ToolPipeline::new();
        pipeline.register(Arc::new(EchoTool {
            calls: calls.clone(),
        }));
        pipeline.add_gate(Arc::new(DenyGate));
        let outcome = pipeline
            .execute(
                &context(&root),
                &ToolCallRequest {
                    id: "c1".into(),
                    name: "echo".into(),
                    arguments: r#"{"value":"hi"}"#.into(),
                },
            )
            .await;
        assert_eq!(outcome.error.unwrap().code, codes::TOOL_DENIED);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn successful_calls_build_a_tool_result_message() {
        let root = std::env::temp_dir();
        let mut pipeline = ToolPipeline::new();
        pipeline.register(Arc::new(EchoTool {
            calls: Arc::new(AtomicUsize::new(0)),
        }));
        let outcome = pipeline
            .execute(
                &context(&root),
                &ToolCallRequest {
                    id: "c1".into(),
                    name: "echo".into(),
                    arguments: r#"{"value":"hi"}"#.into(),
                },
            )
            .await;
        let message = tool_result_message("c1", &outcome);
        assert_eq!(message.role(), "tool");
        assert_eq!(message.text(""), "hi");
    }
}
