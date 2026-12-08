//! Shared core for the two Xgrass shells: one agent, one transcript, one
//! recurrence scheduler. Tauri and Axum only adapt transport around this crate.

pub mod agent;
pub mod config;
pub mod db;
pub mod events;
pub mod history;
pub mod mcp;
pub mod provider_catalog;
pub mod rrule;
pub mod sandbox_env;
pub mod schedule;
pub mod settings;
pub mod skills;
pub mod store;
pub mod tools;
pub mod web;

pub use agent::{AttachmentInput, ChatService};
pub use config::Config;
pub use db::Db;
pub use events::{ChatEvent, QuestionAnswer, QuestionOption, QuestionSpec};
pub use mcp::{McpKeyValueInput, McpServerInput};
pub use schedule::{ScheduleRecord, ScheduleStore};
pub use settings::{Provider, ProviderInput, ProviderModel, ProviderView, Settings};
