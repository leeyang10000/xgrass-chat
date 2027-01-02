//! Standalone Xgrass apps platform library.
//!
//! `xgrass-app` owns the stable app manifest / DTO contracts, dual-channel
//! catalog, atomic package install/export/import, service runtime with process
//! tree cleanup, the loopback gateway and the SQLite WAL app inbox. It never
//! depends on the chat core, harness, sandbox or either shell.

mod activity;
mod catalog;
mod error;
mod gateway;
mod host;
mod inbox;
mod logo;
mod manifest;
mod outbox;
mod package;
mod pty;
mod runtime;
mod types;
mod ui_state;

pub use activity::AppActivityCall;
pub use catalog::{AppConfig, AppManager};
pub use error::{codes, AppError};
pub use host::{
    match_access_token, AccessKind, AppBrowserHost, AppHostApi, AppKnowledgeHost, AppLibraryHost,
    AppScheduleHost, AppTasksHost, AppTtsHost, BrowserStreamMessage, BrowserStreamOptions,
    BrowserStreamOutbound, HostApiRequest, HostFuture, HostKind, LibraryHostRequest,
};
pub use inbox::AppInbox;
pub use logo::{AppLogo, LOGO_MAX_BYTES, LOGO_MAX_DIMENSION, LOGO_MIN_DIMENSION};
pub use manifest::{
    parse_manifest_str, read_manifest_file, service_order, validate_host_compatibility,
    validate_id, validate_logo_path, validate_loopback_url, validate_manifest, validate_relative,
    AppManifest, AppPlatform, HardwareSpec, HostSpec, McpSpec, ParsedManifest, ScriptsSpec,
    ServiceRuntime, ServiceSpec, UiKind, UiSpec, WaitForKind, WaitForSpec,
    SUPPORTED_PROTOCOL_VERSION,
};
pub use outbox::AppOutbox;
pub use pty::{AppPtyAttachment, AppPtyHost, AppPtyOutput, AppPtySession};
pub use types::{
    AppActivityEvent, AppCapabilities, AppChannel, AppDiagnostic, AppEvent, AppExportResult,
    AppHttpMcpCapability, AppKey, AppListPayload, AppMcpCapability, AppMessageInput,
    AppMessageRecord, AppOpenRecord, AppPtySessionInfo, AppSkillCapability, AppStatus, AppSummary,
    HostSettingsView, InstallRoot, TaskContext,
};
