//! Shared core for the two Xgrass shells: one harness conversation, one
//! recurrence scheduler. Tauri and Axum only adapt transport around this crate.

// `ChatService::settings` builds one large `json!` object; each new field
// adds macro recursion depth.
#![recursion_limit = "256"]

pub mod agent_class;
pub mod apps;
pub mod archive;
mod artifact_preview;
pub mod artifacts;
pub mod browser;
pub mod browser_host;
pub mod browser_mcp;
mod browser_rtc;
pub mod capability;
pub mod chat;
pub mod config;
pub mod cua;
pub mod cua_preview_bridge;
pub mod db;
pub mod events;
pub mod handoff;
pub mod history;
pub mod kb;
pub mod knowledge_host;
pub mod library_host;
pub mod live_cua;
pub mod mcp;
pub mod memory;
pub mod mobile_control;
pub mod mobile_cua;
pub mod onnx_host;
pub mod provider_catalog;
pub mod reasoning;
pub mod reasoning_calibration;
pub mod recall;
pub mod rrule;
pub mod runtime;
pub mod sandbox_host;
pub mod schedule;
pub mod schedule_host;
pub mod settings;
pub mod skills;
pub mod subagent_backend;
mod task_draft;
pub mod task_preview;
pub mod tasks_host;
pub mod tts_host;
mod tts_playback;
mod voice_ensure;
pub mod web;
pub mod web_backend;
mod worker_prompt;

pub use chat::{AttachmentInput, ChatService, WorkspaceMention};
pub use config::Config;
pub use db::Db;
pub use events::{
    ChatEvent, ChatEventBus, LiveApprovalAsk, LivePlanReviewAsk, LiveQuestionAsk, LiveSnapshot,
    LiveTool, QuestionAnswer, QuestionOption, QuestionSpec, UserAttachment,
};
pub use mcp::{McpKeyValueInput, McpServerInput};
pub use memory::{MemoryRecord, MemoryStore};
pub use schedule::{ScheduleRecord, ScheduleStore};
pub use settings::DEFAULT_SCREENSHOT_SHORTCUT;
pub use settings::{Provider, ProviderInput, ProviderModel, ProviderView, Settings, WorkerModel};
pub use xgrass_app::{
    AppCapabilities, AppChannel, AppConfig, AppDiagnostic, AppError, AppEvent, AppExportResult,
    AppInbox, AppKey, AppListPayload, AppLogo, AppManager, AppManifest, AppMcpCapability,
    AppMessageInput, AppMessageRecord, AppOpenRecord, AppSkillCapability, AppStatus, AppSummary,
    InstallRoot, TaskContext,
};
