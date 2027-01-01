//! Provider-neutral agent harness: LLM streaming, tool pipeline, JSONL
//! sessions, and the turn/step loop, aligned with DeepSeek Harness.

pub mod agent;
pub mod compaction;
pub mod cua_mcp;
pub mod host;
pub mod http;
pub mod jobs;
pub mod llm;
pub mod mcp;
pub mod mcp_sse;
pub mod memory;
pub mod plan_todo;
pub mod pty;
pub mod reasoning_guard;
pub mod repeat_tool;
pub mod session;
pub mod skills;
pub mod subagent;
pub mod tool;
pub mod tools;
pub mod workspace_changes;

pub use agent::{
    turn_end_reason_value, AgentEvent, AgentLoop, CancelCause, EventSink, SendMode, TurnEndReason,
};
pub use host::{
    AppendFile, ExecutionError, ExecutionErrorCode, FileContent, FileError, FileErrorCode,
    FileInfo, HostFs, HostShell, ShellExecOptions, ShellOutput, ShellOverride, StdHostFs,
    StdHostShell,
};
pub use jobs::{
    register_job_tools, Job, JobCause, JobCompletion, JobKillTool, JobListTool, JobNotification,
    JobNotifier, JobOutputTool, JobRegistry, JobStatus,
};
pub use llm::{
    AssistantStreamRecord, AttachmentRef, ContentBlock, FinishReason, GenerateOptions, LlmAdapter,
    LlmCallConfig, LlmError, LlmFailure, LlmRuntime, LlmStream, Message, MessageSource,
    ModelProfile, ProviderRoute, StreamChunk, TokenUsage, ToolHistory, ToolSchema,
};
pub use mcp::{McpEvent, McpEventSink, McpManager, McpServerConfig, McpTransport};
pub use memory::MemorySnapshot;
pub use plan_todo::{
    first_heading, plan_narration, plan_policy_section, ComposerMode, ExitPlanModeTool,
    MemoryTodoStore, PlanMode, PlanModeGate, PlanProjection, PlanReviewOutcome, PlanReviewer,
    TodoBackend, TodoItem, TodoStatus, TodoWriteTool, PLAN_READ_ONLY_TOOLS,
};
pub use pty::{
    pty_mcp_tool_names, register_terminal_tools, PtyManager, PtyMcpProvider, PtyOwner, PtySession,
    RawOutputEvent, TerminalPage,
};
pub use session::{
    AppendOptions, Compression, Session, SessionError, SessionEvent, SessionHeader,
    SessionStoreConfig, SurfaceOp, SESSION_FORMAT_VERSION,
};
pub use skills::{
    format_skill_invocation, format_skills_for_system_prompt, Skill, SkillCatalog, SkillTool,
};
pub use subagent::{agent_message, LiveAgentInfo, SubagentBackend, SubagentStatus};
pub use tool::{
    Tool, ToolCallRequest, ToolContext, ToolErrorInfo, ToolGate, ToolOutcome, ToolPipeline,
};
pub use tools::app::{AppBackend, AppTool};
pub use tools::memory::{MemoryBackend, MemoryTool};
pub use tools::orchestrator::{register_orchestrator_tools, OrchestratorBackend};
pub use tools::product::{
    AskUserQuestionTool, QuestionAsker, ScheduleBackend, ScheduleCreateTool, ScheduleEditTool,
    ScheduleListTool, ScheduleViewTool, WebBackend, WebFetchTool, WebSearchTool,
};
pub use tools::sandbox_gate::{SandboxApproval, SandboxEscalationGate, SandboxEscalationRequest};
pub use tools::worker::{PromoteBackend, PromoteTool, SummaryBackend, SummaryTool};
pub use tools::{builtin_pipeline, register_builtin_tools, BuiltinToolOptions};
pub use workspace_changes::{
    merge_session_events, TurnRecorder, WorkspaceChangedFile, WorkspaceChangesGate,
    WorkspaceChangesLimits, WorkspaceChangesSummary, WorkspaceDiffHunk, WorkspaceFileDiff,
    WorkspaceSnapshot,
};
