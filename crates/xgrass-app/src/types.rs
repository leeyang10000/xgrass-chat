//! Frozen public DTOs shared with `xgrass-core`, the two shells and the UI.
//! The UI `types.ts` mirrors these field names one-to-one.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{codes, AppError};
use crate::manifest::{AppI18nText, AppPlatform, HardwareSpec};

/// Which install root an app belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppChannel {
    Dev,
    Release,
}

impl AppChannel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dev => "dev",
            Self::Release => "release",
        }
    }
}

impl fmt::Display for AppChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AppChannel {
    type Err = AppError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "dev" => Ok(Self::Dev),
            "release" => Ok(Self::Release),
            other => Err(AppError::new(
                codes::INVALID_CHANNEL,
                format!("unknown app channel {other:?}; expected dev or release"),
            )),
        }
    }
}

/// Stable app identity across both channels. Serializes as
/// `release:{id}` or `dev:{task_id}:{id}`; the UI never builds paths.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AppKey {
    Release { id: String },
    Dev { task_id: i64, id: String },
}

impl AppKey {
    pub fn release(id: impl Into<String>) -> Self {
        Self::Release { id: id.into() }
    }

    pub fn dev(task_id: i64, id: impl Into<String>) -> Self {
        Self::Dev {
            task_id,
            id: id.into(),
        }
    }

    pub fn channel(&self) -> AppChannel {
        match self {
            Self::Release { .. } => AppChannel::Release,
            Self::Dev { .. } => AppChannel::Dev,
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Self::Release { id } | Self::Dev { id, .. } => id,
        }
    }

    pub fn task_id(&self) -> Option<i64> {
        match self {
            Self::Release { .. } => None,
            Self::Dev { task_id, .. } => Some(*task_id),
        }
    }

    /// Canonical key string. Also the `Display` form.
    pub fn as_string(&self) -> String {
        match self {
            Self::Release { id } => format!("release:{id}"),
            Self::Dev { task_id, id } => format!("dev:{task_id}:{id}"),
        }
    }

    pub fn parse(raw: &str) -> Result<Self, AppError> {
        let parts: Vec<&str> = raw.trim().split(':').collect();
        match parts.as_slice() {
            ["release", id] if !id.is_empty() => Ok(Self::release(*id)),
            ["dev", task_id, id] if !id.is_empty() => {
                let task_id = task_id.parse::<i64>().map_err(|_| {
                    AppError::new(
                        codes::INVALID_ARGUMENTS,
                        format!("invalid dev app key {raw:?}: task id must be an integer"),
                    )
                })?;
                Ok(Self::dev(task_id, *id))
            }
            _ => Err(AppError::new(
                codes::INVALID_ARGUMENTS,
                format!(
                    "invalid app key {raw:?}; expected release:{{id}} or dev:{{taskId}}:{{id}}"
                ),
            )),
        }
    }
}

impl fmt::Display for AppKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_string())
    }
}

impl Serialize for AppKey {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.as_string())
    }
}

impl<'de> Deserialize<'de> for AppKey {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

/// Task identity for dev-channel installs, scaffold and worker visibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskContext {
    pub task_id: i64,
}

impl TaskContext {
    pub fn new(task_id: i64) -> Self {
        Self { task_id }
    }
}

/// Resolved install directory triple for one app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallRoot {
    pub channel: AppChannel,
    pub app_dir: PathBuf,
    pub data_dir: PathBuf,
    pub task_id: Option<i64>,
}

/// Whether an app is currently installed-and-stopped, running, failed or was
/// just uninstalled (the last status appears only in a state-changed event).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppStatus {
    Stopped,
    Running,
    Error,
    Uninstalled,
}

impl AppStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Running => "running",
            Self::Error => "error",
            Self::Uninstalled => "uninstalled",
        }
    }
}

/// One app as the Launchpad and worker tools see it. Never carries tokens,
/// process handles or absolute local paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSummary {
    /// Stable key (`release:{id}` / `dev:{taskId}:{id}`).
    pub key: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    /// Optional localized name/description overrides from `app.json`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub i18n: BTreeMap<String, AppI18nText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Opaque logo revision (`[A-Za-z0-9._-]{1,64}`, the first 12 hex digits of
    /// the logo file's SHA-256). Omitted when the app has no valid logo. It is
    /// the cache key for `GET /api/apps/logo?key=..&rev=..` and never a path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub channel: AppChannel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<i64>,
    pub status: AppStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub diagnostics: Vec<String>,
    /// `static` or `url`.
    pub ui_type: String,
    #[serde(default)]
    pub services: Vec<String>,
    #[serde(default)]
    pub mcp_servers: Vec<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    /// Workspace-relative-ish install location for worker list/get:
    /// `apps/{id}` for release, `tasks/{taskId}/apps/{id}` for dev.
    pub path: String,
    /// Seeded from the bundled `built-in-apps/` tree (marked by `.builtin`).
    /// Built-in apps cannot be uninstalled or replaced by an install/zip.
    #[serde(default)]
    pub builtin: bool,
    /// Whether Launchpad opens a fresh tab on every click. Defaults to true;
    /// `false` makes the host focus the existing tab for this app.
    #[serde(default = "default_multi_instance")]
    pub multi_instance: bool,
    /// Host semver requirement declared by the manifest (omitted = any).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xgrass_chat_version_requirement: Option<String>,
    /// Declared supported operating systems (empty = all platforms).
    #[serde(default)]
    pub platforms: Vec<AppPlatform>,
    /// Optional architecture constraint and display-only hardware notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware: Option<HardwareSpec>,
}

fn default_multi_instance() -> bool {
    true
}

/// One failed catalog scan that did not produce a usable app. Never blocks the
/// rest of the catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppDiagnostic {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub message: String,
}

/// Payload of `apps_list` and the `AppList` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppListPayload {
    pub apps: Vec<AppSummary>,
    #[serde(default)]
    pub diagnostics: Vec<AppDiagnostic>,
}

/// Body an app (or the shell on its behalf) posts to the message gateway.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppMessageInput {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markdown: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
}

/// One app-to-lead message as persisted in history (`assistant.appMessages`)
/// and delivered by the `AppMessage` event. No token or absolute path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppMessageRecord {
    pub id: String,
    pub app_key: String,
    pub app_id: String,
    pub app_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_icon: Option<String>,
    pub app_channel: AppChannel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_task_id: Option<i64>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markdown: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
    pub timestamp: i64,
}

/// Result of opening an app: the refreshed summary plus the only URL the
/// frontend may load in its iframe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppOpenRecord {
    pub app: AppSummary,
    pub url: String,
}

/// Co-process HTTP MCP endpoint capability. The endpoint lives inside the
/// app's own service process and is only reachable through the gateway's
/// authenticated internal MCP bridge; `url` points at that bridge.
#[derive(Clone, PartialEq, Eq)]
pub struct AppHttpMcpCapability {
    pub service: String,
    pub path: String,
    /// Gateway internal MCP bridge URL (short-lived task/run bound token is
    /// passed as the Authorization bearer header).
    pub url: String,
    /// Per-capability bearer token. Never serialized into UI events or logs.
    pub token: String,
}

impl fmt::Debug for AppHttpMcpCapability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppHttpMcpCapability")
            .field("service", &self.service)
            .field("path", &self.path)
            .field("url", &self.url)
            .field("token", &"<redacted>")
            .finish()
    }
}

/// A running app's manifest-declared MCP server, ready for core to translate
/// into a harness MCP config. `env` contains per-app tokens and must never be
/// serialized into UI events or logs.
#[derive(Clone)]
pub struct AppMcpCapability {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub cwd: PathBuf,
    /// Set only for `command: "host"` servers whose manifest declared and
    /// validated the corresponding host capability.
    pub host_kind: Option<crate::host::HostKind>,
    /// Set for in-service Streamable HTTP MCP endpoints. When present the
    /// server is not spawned as a stdio child process.
    pub http: Option<AppHttpMcpCapability>,
    /// Public worker tool name → MCP tool name on this server.
    pub aliases: BTreeMap<String, String>,
}

impl fmt::Debug for AppMcpCapability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppMcpCapability")
            .field("name", &self.name)
            .field("command", &self.command)
            .field("args", &self.args)
            .field("env_keys", &self.env.keys().collect::<Vec<_>>())
            .field("cwd", &self.cwd)
            .field("host_kind", &self.host_kind)
            .field("http", &self.http)
            .field("aliases", &self.aliases)
            .finish()
    }
}

/// One parsed skill file provided by a running app. Core turns this into a
/// harness `Skill` whose `file_path` is `app://{key}/{name}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSkillCapability {
    pub name: String,
    pub description: String,
    pub content: String,
    pub when_to_use: Option<String>,
    pub skill_uri: String,
    pub relative_path: String,
}

/// Capability snapshot for one running app. Only returned for apps visible to
/// the current task (release anywhere, dev only in its own task).
#[derive(Debug, Clone)]
pub struct AppCapabilities {
    pub key: AppKey,
    pub app_id: String,
    pub app_name: String,
    pub channel: AppChannel,
    pub task_id: Option<i64>,
    pub skills: Vec<AppSkillCapability>,
    pub mcp: Vec<AppMcpCapability>,
}

/// Lifecycle / inbox notifications emitted by `AppManager`. Core is the only
/// consumer allowed to turn these into chat events or wake the lead.
#[derive(Debug, Clone)]
pub enum AppEvent {
    /// The installed catalog changed (install, uninstall, scaffold, rescan).
    CatalogChanged,
    /// One app's run status changed (installed/started/stopped/failed/removed).
    StateChanged(AppSummary),
    /// An app message entered the inbox and is ready for core to drain.
    MessageQueued { key: AppKey },
    /// One public worker tool activity update for a running app. Core forwards
    /// the same public payload onto its ChatEvent stream for host UI feedback.
    Activity {
        key: AppKey,
        event: AppActivityEvent,
    },
}

/// One public worker-tool activity event for an app run generation. `detail`
/// is restricted to allow-listed public fields; tokens, tool arguments, raw
/// output and paths are never included.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppActivityEvent {
    pub call_id: String,
    pub source: String,
    pub server: String,
    pub tool: String,
    /// `started`, `succeeded`, `failed` or `cancelled`.
    pub phase: String,
    pub ts: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Value>,
}

/// Metadata for one live PTY session exposed to the Terminal app UI. Never
/// carries absolute cwd paths or process tokens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppPtySessionInfo {
    pub id: String,
    /// `user` or `worker`.
    pub owner: String,
    pub name: String,
    pub alive: bool,
    pub total_lines: usize,
}

/// Result of exporting one app zip to a path chosen by the shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppExportResult {
    pub key: String,
    pub file_name: String,
    pub destination: String,
}

/// Public host appearance snapshot exposed read-only to running apps. Never
/// carries API keys, provider URLs, proxy settings or agent/browser policies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostSettingsView {
    /// `zh` or `en`.
    pub locale: String,
    /// `light`, `dark` or `system`.
    pub theme: String,
    /// Host palette id: `neutral`, `warm`, `forest`, `ocean`, `dusk` or `graphite`.
    pub palette: String,
    /// Transcript font size in px.
    pub font_size: u32,
    /// Current workspace directory.
    pub workdir: String,
    /// Resolved scheme for `theme=system`: `light` or `dark`.
    pub color_scheme: String,
}
