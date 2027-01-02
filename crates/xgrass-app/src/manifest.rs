//! App manifest model, parsing and validation.
//!
//! The JSON document uses camelCase keys (`waitFor`, `dependsOn`, `timeoutMs`)
//! and rejects unknown fields so typos fail loudly instead of being ignored.
//! `channel` is required for new apps; catalog scans and legacy packages may
//! infer it from the target install root and surface that as a diagnostic.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{codes, AppError};
use crate::types::AppChannel;

/// Operating systems an app manifest can require. `platforms` is empty when
/// the app supports every OS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppPlatform {
    Windows,
    Macos,
    Linux,
}

impl AppPlatform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Macos => "macos",
            Self::Linux => "linux",
        }
    }
}

/// Optional hardware declaration. `arch` and host compatibility are checked
/// at install/import time; `minMemoryMb` and `description` are display-only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HardwareSpec {
    #[serde(default)]
    pub arch: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_memory_mb: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiKind {
    Static,
    Url,
}

impl UiKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::Url => "url",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UiSpec {
    #[serde(rename = "type")]
    pub kind: UiKind,
    pub entry: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServiceRuntime {
    Python,
    Node,
    Command,
}

impl ServiceRuntime {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Python => "python",
            Self::Node => "node",
            Self::Command => "command",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WaitForKind {
    #[default]
    Tcp,
    Http,
}

fn default_wait_timeout_ms() -> u64 {
    10_000
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaitForSpec {
    #[serde(rename = "type", default)]
    pub kind: WaitForKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default = "default_wait_timeout_ms")]
    pub timeout_ms: u64,
}

/// Highest app protocol version understood by this host. Manifests that omit
/// `protocolVersion` are treated as version 1 (the original protocol).
pub const SUPPORTED_PROTOCOL_VERSION: u32 = 1;

fn default_protocol_version() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServiceSpec {
    pub id: String,
    pub runtime: ServiceRuntime,
    /// Script path relative to the app root, or the program name for
    /// `runtime = "command"`.
    pub script: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Fixed port for legacy manifests. When omitted the runtime allocates a
    /// fresh loopback port for every run generation and exposes it to the
    /// process through `XGRASS_SERVICE_PORT` / `PORT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_for: Option<WaitForSpec>,
    #[serde(default)]
    pub depends_on: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct McpSpec {
    pub name: String,
    /// stdio command. Empty for co-process HTTP MCP servers that are served by
    /// a declared app service (`service` + `path`).
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// HTTP MCP: id of the declared service that hosts the endpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    /// HTTP MCP: absolute path on the service (for example `/mcp`). Never
    /// exposed through the UI `/service` proxy or the relay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Whether the app runtime owns this server. Version 1 only supports
    /// runtime-managed servers, so `false` is rejected explicitly.
    #[serde(default = "default_true")]
    pub managed: bool,
    /// Public worker tool names mapped onto this server's MCP tools. Keys are
    /// the unprefixed names workers already know (`browse_documents`); values
    /// are the MCP tool names on this server (`browse_documents` or `focus`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub aliases: BTreeMap<String, String>,
}

impl McpSpec {
    /// True when this manifest entry declares an in-service HTTP MCP endpoint.
    pub fn is_http_mcp(&self) -> bool {
        self.service.is_some() || self.path.is_some()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScriptsSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub init: Option<String>,
}

/// Host-provided capabilities a built-in app may opt into. Only seeded
/// built-in apps may declare these; ordinary installs reject them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostSpec {
    #[serde(default)]
    pub pty: bool,
    #[serde(default)]
    pub browser: bool,
    #[serde(default)]
    pub library: bool,
    #[serde(default)]
    pub tasks: bool,
    #[serde(default)]
    pub knowledge: bool,
    #[serde(default)]
    pub schedule: bool,
    #[serde(default)]
    pub tts: bool,
}

impl HostSpec {
    /// Whether any host capability is declared.
    pub fn any(&self) -> bool {
        self.pty
            || self.browser
            || self.library
            || self.tasks
            || self.knowledge
            || self.schedule
            || self.tts
    }

    /// Whether the named capability kind is declared.
    pub fn allows(&self, kind: crate::host::HostKind) -> bool {
        match kind {
            crate::host::HostKind::Pty => self.pty,
            crate::host::HostKind::Browser => self.browser,
            crate::host::HostKind::Library => self.library,
            crate::host::HostKind::Tasks => self.tasks,
            crate::host::HostKind::Knowledge => self.knowledge,
            crate::host::HostKind::Schedule => self.schedule,
            crate::host::HostKind::Tts => self.tts,
        }
    }
}

/// Optional per-locale display text for an app (`i18n[locale]`).
/// Top-level `name` / `description` stay the default/English fallback.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppI18nText {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppManifest {
    pub id: String,
    /// Version of the app/host protocol this package speaks. Defaults to 1
    /// for packages created before the field existed. Unknown required
    /// versions are rejected at parse/validate time.
    #[serde(default = "default_protocol_version")]
    pub protocol_version: u32,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    /// Optional localized display name/description keyed by locale (for
    /// example `zh`). Missing fields fall back to the top-level text.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub i18n: BTreeMap<String, AppI18nText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Optional logo: a `/`-separated PNG path relative to `app/` (for example
    /// `assets/logo.png`). Syntax is checked by `validate_logo_path`; the file
    /// is validated when summaries are built, and `icon` stays the fallback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Filled in by validation; `None` before parsing means legacy inference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<AppChannel>,
    pub ui: UiSpec,
    #[serde(default = "default_true")]
    pub multi_instance: bool,
    #[serde(default)]
    pub services: Vec<ServiceSpec>,
    #[serde(default)]
    pub host: HostSpec,
    /// When true the catalog starts this installed app with the other
    /// autostarted packages after host bridges are attached. Ordinary apps
    /// default to false. A manually stopped app is never restarted by chat,
    /// settings rebuilds or outbox events.
    #[serde(default)]
    pub autostart: bool,
    /// Versioned outbound Host API capabilities this app requests (for example
    /// `messages.deliver`, `events.poll`, `identity.read`). Grants are still
    /// authorized at runtime per subject/task/settings policy.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub mcp: Vec<McpSpec>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub scripts: ScriptsSpec,
    /// Host `semver::VersionReq` requirement (for example `>=0.1.0`).
    /// Omitted means no host-version restriction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xgrass_chat_version_requirement: Option<String>,
    /// Supported operating systems. Empty or omitted means every platform.
    #[serde(default)]
    pub platforms: Vec<AppPlatform>,
    /// Optional architecture restriction plus display-only hardware notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware: Option<HardwareSpec>,
}

impl AppManifest {
    pub fn resolved_channel(&self) -> Option<AppChannel> {
        self.channel
    }
}

/// Result of parsing one manifest with optional channel inference.
#[derive(Debug, Clone)]
pub struct ParsedManifest {
    pub manifest: AppManifest,
    pub channel: AppChannel,
    pub diagnostics: Vec<String>,
}

/// Parse a manifest from text. `inferred_channel` is supplied by catalog scans
/// and directory installs; import from zip passes `None` so a missing channel
/// cannot be guessed from archive paths.
pub fn parse_manifest_str(
    raw: &str,
    inferred_channel: Option<AppChannel>,
) -> Result<ParsedManifest, AppError> {
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let mut manifest: AppManifest = serde_json::from_str(raw)
        .map_err(|error| AppError::invalid_manifest(format!("parse app.json: {error}")))?;
    let mut diagnostics = Vec::new();
    let channel = match (manifest.channel, inferred_channel) {
        (Some(declared), Some(inferred)) if declared != inferred => {
            return Err(AppError::new(
                codes::INVALID_CHANNEL,
                format!(
                    "manifest channel {declared} does not match the install target ({inferred})"
                ),
            ));
        }
        (Some(declared), _) => declared,
        (None, Some(inferred)) => {
            diagnostics.push(format!(
                "manifest channel is missing; inferred {inferred} from the install path"
            ));
            inferred
        }
        (None, None) => {
            return Err(AppError::new(
                codes::INVALID_CHANNEL,
                "manifest channel is required (dev or release)",
            ));
        }
    };
    manifest.channel = Some(channel);
    validate_manifest(&manifest, channel)?;
    Ok(ParsedManifest {
        manifest,
        channel,
        diagnostics,
    })
}

pub fn read_manifest_file(
    path: &Path,
    inferred_channel: Option<AppChannel>,
) -> Result<ParsedManifest, AppError> {
    let raw = std::fs::read_to_string(path)
        .map_err(|error| AppError::io(format!("read {}", path.display()), error))?;
    parse_manifest_str(&raw, inferred_channel)
}

/// Validate the manifest against its resolved channel. Pure lexical checks;
/// filesystem containment is verified by catalog/package/runtime.
pub fn validate_manifest(manifest: &AppManifest, channel: AppChannel) -> Result<(), AppError> {
    validate_id(&manifest.id)?;
    if manifest.protocol_version == 0 || manifest.protocol_version > SUPPORTED_PROTOCOL_VERSION {
        return Err(AppError::new(
            codes::UNSUPPORTED,
            format!(
                "app {} requires protocolVersion {}, but this host supports up to {}",
                manifest.id, manifest.protocol_version, SUPPORTED_PROTOCOL_VERSION
            ),
        ));
    }
    validate_capabilities(&manifest.capabilities)?;
    if manifest.name.trim().is_empty() {
        return Err(AppError::invalid_manifest(
            "manifest name must not be empty",
        ));
    }
    if manifest.version.trim().is_empty() {
        return Err(AppError::invalid_manifest(
            "manifest version must not be empty",
        ));
    }
    for (locale, text) in &manifest.i18n {
        if locale.trim().is_empty() {
            return Err(AppError::invalid_manifest(
                "manifest i18n locale key must not be empty",
            ));
        }
        if let Some(name) = &text.name {
            if name.trim().is_empty() {
                return Err(AppError::invalid_manifest(format!(
                    "manifest i18n.{locale}.name must not be empty"
                )));
            }
        }
        if let Some(description) = &text.description {
            if description.trim().is_empty() {
                return Err(AppError::invalid_manifest(format!(
                    "manifest i18n.{locale}.description must not be empty"
                )));
            }
        }
    }
    if let Some(requirement) = &manifest.xgrass_chat_version_requirement {
        let requirement = requirement.trim();
        if requirement.is_empty() {
            return Err(AppError::invalid_manifest(
                "xgrassChatVersionRequirement must not be empty",
            ));
        }
        semver::VersionReq::parse(requirement).map_err(|error| {
            AppError::invalid_manifest(format!(
                "invalid xgrassChatVersionRequirement {requirement:?}: {error}"
            ))
        })?;
    }
    if let Some(declared) = manifest.channel {
        if declared != channel {
            return Err(AppError::new(
                codes::INVALID_CHANNEL,
                format!(
                    "manifest channel {declared} does not match the install target ({channel})"
                ),
            ));
        }
    }
    if let Some(logo) = &manifest.logo {
        validate_logo_path(logo)?;
    }
    match manifest.ui.kind {
        UiKind::Static => {
            validate_relative(&manifest.ui.entry, "ui.entry")?;
        }
        UiKind::Url => {
            validate_loopback_url(&manifest.ui.entry, "ui.entry")?;
        }
    }

    let mut service_ids = BTreeSet::new();
    let mut ports = BTreeSet::new();
    for service in &manifest.services {
        validate_service_id(&service.id)?;
        if !service_ids.insert(service.id.clone()) {
            return Err(AppError::new(
                codes::DUPLICATE_SERVICE,
                format!("duplicate service id {:?}", service.id),
            ));
        }
        if service.script.trim().is_empty() {
            return Err(AppError::invalid_manifest(format!(
                "service {:?} is missing script",
                service.id
            )));
        }
        match service.runtime {
            ServiceRuntime::Python | ServiceRuntime::Node => {
                validate_relative(&service.script, "service.script")?;
            }
            ServiceRuntime::Command => {
                if looks_like_path(&service.script) {
                    validate_relative(&service.script, "service.script")?;
                } else if service.script.contains("..") || service.script.contains('/') {
                    return Err(AppError::new(
                        codes::PATH_ESCAPE,
                        format!(
                            "service {:?} script {:?} escapes the app root",
                            service.id, service.script
                        ),
                    ));
                }
            }
        }
        if let Some(port) = service.port {
            if port == 0 {
                return Err(AppError::new(
                    codes::PORT_CONFLICT,
                    format!("service {:?} declares invalid port 0", service.id),
                ));
            }
            if !ports.insert(port) {
                return Err(AppError::new(
                    codes::PORT_CONFLICT,
                    format!("port {port} is declared by more than one service"),
                ));
            }
        }
        if let Some(wait) = &service.wait_for {
            if wait.timeout_ms == 0 {
                return Err(AppError::invalid_manifest(format!(
                    "service {:?} waitFor.timeoutMs must be greater than 0",
                    service.id
                )));
            }
            // A service without a fixed port receives a runtime-allocated
            // loopback port; waitFor probes that allocated port.
            if wait.kind == WaitForKind::Http {
                if let Some(path) = wait.path.as_deref() {
                    if !path.starts_with('/') {
                        return Err(AppError::invalid_manifest(format!(
                            "service {:?} waitFor.path must start with '/'",
                            service.id
                        )));
                    }
                }
            }
        }
    }
    // Dependency references and cycles.
    for service in &manifest.services {
        for dep in &service.depends_on {
            if !service_ids.contains(dep) {
                return Err(AppError::invalid_manifest(format!(
                    "service {:?} depends on unknown service {dep:?}",
                    service.id
                )));
            }
            if dep == &service.id {
                return Err(AppError::new(
                    codes::DEPENDENCY_CYCLE,
                    format!("service {:?} depends on itself", service.id),
                ));
            }
        }
    }
    service_order(&manifest.services)?;

    let mut mcp_names = BTreeSet::new();
    for server in &manifest.mcp {
        validate_mcp_name(&server.name)?;
        if !mcp_names.insert(server.name.clone()) {
            return Err(AppError::invalid_manifest(format!(
                "duplicate mcp server name {:?}",
                server.name
            )));
        }
        if !server.managed {
            return Err(AppError::invalid_manifest(format!(
                "mcp server {:?} sets managed=false; only runtime-managed MCP servers are supported",
                server.name
            )));
        }
        for (public, tool) in &server.aliases {
            if public.trim().is_empty() || tool.trim().is_empty() {
                return Err(AppError::invalid_manifest(format!(
                    "mcp server {:?} has an empty alias mapping",
                    server.name
                )));
            }
            if public.len() > 64 || tool.len() > 64 {
                return Err(AppError::invalid_manifest(format!(
                    "mcp server {:?} alias names must be at most 64 characters",
                    server.name
                )));
            }
        }
        if server.is_http_mcp() {
            let (Some(service_id), Some(path)) = (&server.service, &server.path) else {
                return Err(AppError::invalid_manifest(format!(
                    "mcp server {:?} must declare both service and path for HTTP MCP",
                    server.name
                )));
            };
            if !service_ids.contains(service_id) {
                return Err(AppError::invalid_manifest(format!(
                    "mcp server {:?} references unknown service {service_id:?}",
                    server.name
                )));
            }
            if !server.command.trim().is_empty()
                || !server.args.is_empty()
                || !server.env.is_empty()
            {
                return Err(AppError::invalid_manifest(format!(
                    "mcp server {:?} is HTTP MCP (service/path) and must not declare command, args or env",
                    server.name
                )));
            }
            validate_mcp_http_path(server, path)?;
            continue;
        }
        if server.command.trim().is_empty() {
            return Err(AppError::invalid_manifest(format!(
                "mcp server {:?} is missing command (or declare service + path for HTTP MCP)",
                server.name
            )));
        }
        if server.command.trim() == "host" {
            let Some(kind) = crate::host::HostKind::from_mcp_name(&server.name) else {
                return Err(AppError::invalid_manifest(format!(
                    "mcp server {:?} uses command \"host\" but host capabilities are only pty, browser, library, tasks, knowledge, schedule and tts",
                    server.name
                )));
            };
            if !manifest.host.allows(kind) {
                return Err(AppError::invalid_manifest(format!(
                    "mcp server {:?} uses command \"host\" but the manifest does not declare host.{}=true",
                    server.name,
                    kind.as_str()
                )));
            }
        }
    }
    for skill in &manifest.skills {
        validate_relative(skill, "skills[]")?;
    }
    if let Some(script) = &manifest.scripts.install {
        validate_relative(script, "scripts.install")?;
    }
    if let Some(script) = &manifest.scripts.init {
        validate_relative(script, "scripts.init")?;
    }
    Ok(())
}

/// Validate host-dependent manifest requirements at install / zip import /
/// replace time. Catalog scans deliberately skip this so an app that was
/// installed under an older or different host still appears in the catalog.
pub fn validate_host_compatibility(manifest: &AppManifest) -> Result<(), AppError> {
    if let Some(raw) = &manifest.xgrass_chat_version_requirement {
        let raw = raw.trim();
        let requirement = semver::VersionReq::parse(raw).map_err(|error| {
            AppError::invalid_manifest(format!(
                "invalid xgrassChatVersionRequirement {raw:?}: {error}"
            ))
        })?;
        let host_raw = env!("CARGO_PKG_VERSION");
        let host = semver::Version::parse(host_raw).map_err(|error| {
            AppError::invalid_manifest(format!("invalid host version {host_raw:?}: {error}"))
        })?;
        if !requirement.matches(&host) {
            return Err(AppError::invalid_manifest(format!(
                "app {:?} requires xgrass-chat {raw}, but this host is {host_raw}",
                manifest.id
            )));
        }
    }
    if !manifest.platforms.is_empty() {
        let current = std::env::consts::OS;
        if !manifest
            .platforms
            .iter()
            .any(|platform| platform.as_str() == current)
        {
            let supported: Vec<&str> = manifest
                .platforms
                .iter()
                .map(|platform| platform.as_str())
                .collect();
            return Err(AppError::invalid_manifest(format!(
                "app {:?} supports platforms [{}], but this host is {current}",
                manifest.id,
                supported.join(", ")
            )));
        }
    }
    if let Some(hardware) = &manifest.hardware {
        if !hardware.arch.is_empty() {
            let current = std::env::consts::ARCH;
            if !hardware
                .arch
                .iter()
                .any(|arch| arch.trim().eq_ignore_ascii_case(current))
            {
                return Err(AppError::invalid_manifest(format!(
                    "app {:?} requires hardware.arch [{}], but this host is {current}",
                    manifest.id,
                    hardware.arch.join(", ")
                )));
            }
        }
    }
    Ok(())
}

/// Validate the app id: lowercase `[a-z0-9][a-z0-9_-]{0,63}`.
pub fn validate_id(id: &str) -> Result<(), AppError> {
    let bytes = id.as_bytes();
    let valid_len = (1..=64).contains(&bytes.len());
    let first = bytes
        .first()
        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    let rest = bytes
        .get(1..)
        .unwrap_or_default()
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-');
    if !(valid_len && first && rest) {
        return Err(AppError::new(
            codes::INVALID_ID,
            format!(
                "invalid app id {id:?}: use lowercase letters, digits, '_' or '-' (max 64 chars, starting with a letter or digit)"
            ),
        ));
    }
    Ok(())
}

fn validate_service_id(id: &str) -> Result<(), AppError> {
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return Err(AppError::invalid_manifest("service id must not be empty"));
    };
    if !(first.is_ascii_alphanumeric()) {
        return Err(AppError::invalid_manifest(format!(
            "invalid service id {id:?}: must start with a letter or digit"
        )));
    }
    if id.len() > 64 || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(AppError::invalid_manifest(format!(
            "invalid service id {id:?}: use letters, digits, '_' or '-'"
        )));
    }
    Ok(())
}

fn validate_capabilities(capabilities: &[String]) -> Result<(), AppError> {
    let mut seen = BTreeSet::new();
    for capability in capabilities {
        let trimmed = capability.trim();
        let valid = !trimmed.is_empty()
            && trimmed.len() <= 64
            && trimmed == capability
            && trimmed.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
            })
            && trimmed
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_lowercase);
        if !valid {
            return Err(AppError::invalid_manifest(format!(
                "invalid host capability {capability:?}: use lowercase letters, digits, '.', '_' or '-'"
            )));
        }
        if !seen.insert(trimmed) {
            return Err(AppError::invalid_manifest(format!(
                "duplicate host capability {capability:?}"
            )));
        }
    }
    Ok(())
}

/// Validate the path of an in-service HTTP MCP endpoint. It must stay an
/// explicit single absolute path owned by the app; paths that overlap the
/// public UI service proxy or host namespaces are rejected.
fn validate_mcp_http_path(server: &McpSpec, path: &str) -> Result<(), AppError> {
    let invalid = |reason: &str| {
        AppError::invalid_manifest(format!(
            "mcp server {:?} path {path:?} {reason}",
            server.name
        ))
    };
    if !path.starts_with('/') {
        return Err(invalid("must start with '/'"));
    }
    if path.len() > 128 {
        return Err(invalid("must be at most 128 bytes"));
    }
    if path.contains("://")
        || path.contains('?')
        || path.contains('#')
        || path.contains('\\')
        || path.contains('%')
        || path.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(invalid(
            "must be a plain absolute path without query/fragment/escapes",
        ));
    }
    if path == "/" || path.ends_with('/') {
        return Err(invalid("must name a concrete endpoint path"));
    }
    let segments: Vec<&str> = path[1..].split('/').collect();
    if segments
        .iter()
        .any(|segment| segment.is_empty() || *segment == "." || *segment == "..")
    {
        return Err(invalid("contains an invalid path segment"));
    }
    let lower = path.to_ascii_lowercase();
    if lower.starts_with("/service")
        || lower.starts_with("/apps")
        || lower.starts_with("/api")
        || lower.starts_with("/internal")
    {
        return Err(invalid(
            "uses a reserved host prefix; choose an app-private path such as /mcp",
        ));
    }
    Ok(())
}

fn validate_mcp_name(name: &str) -> Result<(), AppError> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(AppError::invalid_manifest("mcp name must not be empty"));
    };
    if !first.is_ascii_alphanumeric()
        || name.len() > 64
        || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(AppError::invalid_manifest(format!(
            "invalid mcp name {name:?}: use letters, digits, '_' or '-'"
        )));
    }
    Ok(())
}

fn looks_like_path(raw: &str) -> bool {
    raw.contains('/') || raw.contains('\\') || raw.starts_with('.')
}

/// Validate a manifest-relative path and normalize it to `/`-separated path
/// components. Rejects absolute paths, drive prefixes, `..` and NUL.
pub fn validate_relative(raw: &str, field: &str) -> Result<PathBuf, AppError> {
    if raw.is_empty() || raw.contains('\0') {
        return Err(AppError::new(
            codes::PATH_ESCAPE,
            format!("{field} must be a non-empty relative path"),
        ));
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(AppError::new(
            codes::PATH_ESCAPE,
            format!("{field} {raw:?} must be relative to the app root"),
        ));
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(AppError::new(
            codes::PATH_ESCAPE,
            format!("{field} {raw:?} must not contain a drive prefix"),
        ));
    }
    let mut normalized = PathBuf::new();
    for part in raw.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => {
                return Err(AppError::new(
                    codes::PATH_ESCAPE,
                    format!("{field} {raw:?} must not contain '..'"),
                ))
            }
            part if part.contains(':') => {
                return Err(AppError::new(
                    codes::PATH_ESCAPE,
                    format!("{field} {raw:?} contains an invalid path segment"),
                ))
            }
            part => normalized.push(part),
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err(AppError::new(
            codes::PATH_ESCAPE,
            format!("{field} must name a path inside the app root"),
        ));
    }
    Ok(normalized)
}

/// Maximum number of `/`-separated segments in the manifest `logo` path.
pub const LOGO_MAX_SEGMENTS: usize = 8;
/// Maximum byte length of the manifest `logo` path.
pub const LOGO_MAX_PATH_BYTES: usize = 128;

/// Lexical validation of the manifest `logo` value: a non-empty `/`-separated
/// relative path (no leading `/`, empty or `.`/`..` segments, backslashes,
/// `:` (drive letters or schemes), NUL or other control characters) of at most
/// [`LOGO_MAX_SEGMENTS`] segments and [`LOGO_MAX_PATH_BYTES`] bytes that ends in
/// `.png` (case-insensitive). Filesystem checks happen in `logo.rs`.
pub fn validate_logo_path(raw: &str) -> Result<(), AppError> {
    let shown = if raw.len() <= LOGO_MAX_PATH_BYTES {
        format!("{raw:?}")
    } else {
        "(too long)".to_string()
    };
    let bad = |reason: &str| AppError::invalid_manifest(format!("logo {shown} {reason}"));
    if raw.trim().is_empty() {
        return Err(bad("must not be empty"));
    }
    if raw.len() > LOGO_MAX_PATH_BYTES {
        return Err(bad(&format!("must be at most {LOGO_MAX_PATH_BYTES} bytes")));
    }
    if raw != raw.trim() {
        return Err(bad("must not have leading or trailing whitespace"));
    }
    if raw.chars().any(char::is_control) {
        return Err(bad("must not contain control characters"));
    }
    if raw.contains('\\') {
        return Err(bad("must use forward slashes"));
    }
    if raw.contains(':') {
        return Err(bad("must not contain ':' (no drive letters or URLs)"));
    }
    if raw.starts_with('/') {
        return Err(bad("must be relative to the app directory"));
    }
    let segments: Vec<&str> = raw.split('/').collect();
    if segments.len() > LOGO_MAX_SEGMENTS {
        return Err(bad(&format!(
            "must have at most {LOGO_MAX_SEGMENTS} segments"
        )));
    }
    for segment in &segments {
        match *segment {
            "" => return Err(bad("must not contain empty segments")),
            "." => return Err(bad("must not contain '.' segments")),
            ".." => return Err(bad("must not contain '..'")),
            _ => {}
        }
    }
    let last = segments.last().copied().unwrap_or_default();
    if last.len() <= 4 || !last.as_bytes()[last.len() - 4..].eq_ignore_ascii_case(b".png") {
        return Err(bad("must name a .png file"));
    }
    Ok(())
}

/// Validate a UI/url target: only an explicit `http://127.0.0.1[:port]/...`
/// address is allowed, so an app can never implicitly reach the public web.
pub fn validate_loopback_url(raw: &str, field: &str) -> Result<(), AppError> {
    const PREFIX: &str = "http://127.0.0.1";
    let value = raw.trim();
    let Some(rest) = value.strip_prefix(PREFIX) else {
        return Err(AppError::invalid_manifest(format!(
            "{field} must be an explicit http://127.0.0.1 address"
        )));
    };
    if rest.contains('@')
        || rest.contains('\\')
        || rest.chars().any(char::is_whitespace)
        || rest.contains('#')
    {
        return Err(AppError::invalid_manifest(format!(
            "{field} contains characters that are not allowed in a loopback URL"
        )));
    }
    match rest.chars().next() {
        None => Ok(()),
        Some('/') | Some('?') => Ok(()),
        Some(':') => {
            let after = &rest[1..];
            let port_end = after
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(after.len());
            let port = &after[..port_end];
            if port.is_empty() {
                return Err(AppError::invalid_manifest(format!(
                    "{field} has an empty port"
                )));
            }
            let port: u16 = port
                .parse()
                .map_err(|_| AppError::invalid_manifest(format!("{field} has an invalid port")))?;
            if port == 0 {
                return Err(AppError::invalid_manifest(format!(
                    "{field} port must not be 0"
                )));
            }
            let after_port = &after[port_end..];
            if after_port.is_empty() || after_port.starts_with('/') || after_port.starts_with('?') {
                Ok(())
            } else {
                Err(AppError::invalid_manifest(format!(
                    "{field} must be a loopback URL"
                )))
            }
        }
        Some(_) => Err(AppError::invalid_manifest(format!(
            "{field} must be an http://127.0.0.1 address"
        ))),
    }
}

/// Topologically order services by `dependsOn`; ties keep manifest array
/// order. Returns service indices.
pub fn service_order(services: &[ServiceSpec]) -> Result<Vec<usize>, AppError> {
    let index_by_id: BTreeMap<&str, usize> = services
        .iter()
        .enumerate()
        .map(|(index, service)| (service.id.as_str(), index))
        .collect();
    let mut indegree = vec![0usize; services.len()];
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); services.len()];
    for (index, service) in services.iter().enumerate() {
        let mut seen = BTreeSet::new();
        for dep in &service.depends_on {
            let Some(&dep_index) = index_by_id.get(dep.as_str()) else {
                return Err(AppError::invalid_manifest(format!(
                    "service {:?} depends on unknown service {dep:?}",
                    service.id
                )));
            };
            if !seen.insert(dep_index) {
                continue;
            }
            indegree[index] += 1;
            dependents[dep_index].push(index);
        }
    }
    let mut order = Vec::with_capacity(services.len());
    let mut emitted = vec![false; services.len()];
    while order.len() < services.len() {
        let next = (0..services.len()).find(|&index| !emitted[index] && indegree[index] == 0);
        let Some(index) = next else {
            let cycle: Vec<&str> = services
                .iter()
                .enumerate()
                .filter(|(i, _)| !emitted[*i])
                .map(|(_, service)| service.id.as_str())
                .collect();
            return Err(AppError::new(
                codes::DEPENDENCY_CYCLE,
                format!("service dependency cycle involving: {}", cycle.join(", ")),
            ));
        };
        emitted[index] = true;
        order.push(index);
        for &dependent in &dependents[index] {
            indegree[dependent] = indegree[dependent].saturating_sub(1);
        }
    }
    Ok(order)
}

/// Resolve a manifest-relative path inside `root`, canonicalizing both and
/// rejecting symlink/path escapes. When `must_exist` is true the target must
/// exist and be a file (or directory when `allow_dir`).
pub(crate) fn resolve_inside(
    root: &Path,
    relative: &str,
    field: &str,
) -> Result<PathBuf, AppError> {
    let relative = validate_relative(relative, field)?;
    let root_canon = std::fs::canonicalize(root)
        .map_err(|error| AppError::io(format!("resolve {}", root.display()), error))?;
    let candidate = root_canon.join(&relative);
    let canonical = std::fs::canonicalize(&candidate).map_err(|error| {
        AppError::new(
            codes::PATH_ESCAPE,
            format!(
                "{field} {:?} does not resolve inside the app: {error}",
                relative
            ),
        )
    })?;
    if !canonical.starts_with(&root_canon) || canonical == root_canon {
        return Err(AppError::new(
            codes::PATH_ESCAPE,
            format!("{field} {:?} escapes the app root", relative),
        ));
    }
    Ok(canonical)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn base() -> serde_json::Value {
        json!({
            "id": "demo_app",
            "name": "Demo",
            "version": "0.1.0",
            "description": "demo",
            "channel": "dev",
            "ui": { "type": "static", "entry": "index.html" }
        })
    }

    #[test]
    fn accepts_a_valid_minimal_manifest() {
        let parsed = parse_manifest_str(&base().to_string(), Some(AppChannel::Dev)).unwrap();
        assert_eq!(parsed.channel, AppChannel::Dev);
        assert_eq!(parsed.manifest.id, "demo_app");
        assert!(parsed.diagnostics.is_empty());
    }

    #[test]
    fn accepts_optional_i18n_name_and_description() {
        use crate::types::{AppStatus, AppSummary};
        let mut value = base();
        value["i18n"] = json!({
            "zh": {
                "name": "演示",
                "description": "中文介绍"
            }
        });
        let parsed = parse_manifest_str(&value.to_string(), Some(AppChannel::Dev)).unwrap();
        let zh = parsed.manifest.i18n.get("zh").expect("zh entry");
        assert_eq!(zh.name.as_deref(), Some("演示"));
        assert_eq!(zh.description.as_deref(), Some("中文介绍"));

        let summary = AppSummary {
            key: "dev:1:demo_app".into(),
            id: "demo_app".into(),
            name: "Demo".into(),
            version: "0.1.0".into(),
            description: "demo".into(),
            i18n: parsed.manifest.i18n.clone(),
            icon: None,
            category: None,
            channel: AppChannel::Dev,
            task_id: Some(1),
            status: AppStatus::Stopped,
            error: None,
            diagnostics: vec![],
            ui_type: "static".into(),
            services: vec![],
            mcp_servers: vec![],
            skills: vec![],
            path: "tasks/1/apps/demo_app".into(),
            builtin: false,
            multi_instance: true,
            xgrass_chat_version_requirement: None,
            platforms: vec![],
            hardware: None,
            logo: None,
        };
        let json = serde_json::to_value(&summary).unwrap();
        assert_eq!(json["i18n"]["zh"]["name"], "演示");

        let mut bad = base();
        bad["i18n"] = json!({ "zh": { "name": "  " } });
        assert!(parse_manifest_str(&bad.to_string(), Some(AppChannel::Dev)).is_err());
        let mut bad = base();
        bad["i18n"] = json!({ "zh": { "unknown": "x" } });
        assert!(parse_manifest_str(&bad.to_string(), Some(AppChannel::Dev)).is_err());
    }

    #[test]
    fn rejects_missing_fields_and_unknown_fields() {
        let mut value = base();
        value.as_object_mut().unwrap().remove("ui");
        assert!(parse_manifest_str(&value.to_string(), None).is_err());

        let mut value = base();
        value["unexpected"] = json!(true);
        let error = parse_manifest_str(&value.to_string(), None).unwrap_err();
        assert_eq!(error.code, codes::INVALID_MANIFEST);
    }

    #[test]
    fn rejects_invalid_ids_and_channels() {
        for id in ["", "Upper", "../x", "a/b", "-lead", "a b", &"a".repeat(65)] {
            let mut value = base();
            value["id"] = json!(id);
            assert!(
                parse_manifest_str(&value.to_string(), None).is_err(),
                "{id}"
            );
        }
        let mut value = base();
        value["channel"] = json!("beta");
        assert!(parse_manifest_str(&value.to_string(), None).is_err());
        let mut value = base();
        value["channel"] = json!("release");
        let error = parse_manifest_str(&value.to_string(), Some(AppChannel::Dev)).unwrap_err();
        assert_eq!(error.code, codes::INVALID_CHANNEL);
    }

    #[test]
    fn infers_missing_channel_only_with_a_diagnostic() {
        let mut value = base();
        value.as_object_mut().unwrap().remove("channel");
        let error = parse_manifest_str(&value.to_string(), None).unwrap_err();
        assert_eq!(error.code, codes::INVALID_CHANNEL);
        let parsed = parse_manifest_str(&value.to_string(), Some(AppChannel::Release)).unwrap();
        assert_eq!(parsed.channel, AppChannel::Release);
        assert_eq!(parsed.diagnostics.len(), 1);
        assert!(parsed.diagnostics[0].contains("inferred"));
    }

    #[test]
    fn detects_dependency_cycles_unknown_dependencies_and_duplicates() {
        let mut value = base();
        value["services"] = json!([
            { "id": "a", "runtime": "command", "script": "node", "dependsOn": ["b"] },
            { "id": "b", "runtime": "command", "script": "node", "dependsOn": ["a"] }
        ]);
        let error = parse_manifest_str(&value.to_string(), None).unwrap_err();
        assert_eq!(error.code, codes::DEPENDENCY_CYCLE);

        let mut value = base();
        value["services"] = json!([
            { "id": "a", "runtime": "command", "script": "node", "dependsOn": ["missing"] }
        ]);
        assert!(parse_manifest_str(&value.to_string(), None).is_err());

        let mut value = base();
        value["services"] = json!([
            { "id": "a", "runtime": "command", "script": "node" },
            { "id": "a", "runtime": "command", "script": "node" }
        ]);
        let error = parse_manifest_str(&value.to_string(), None).unwrap_err();
        assert_eq!(error.code, codes::DUPLICATE_SERVICE);

        let mut value = base();
        value["services"] = json!([
            { "id": "a", "runtime": "command", "script": "node", "port": 8080 },
            { "id": "b", "runtime": "command", "script": "node", "port": 8080 }
        ]);
        let error = parse_manifest_str(&value.to_string(), None).unwrap_err();
        assert_eq!(error.code, codes::PORT_CONFLICT);
    }

    #[test]
    fn orders_services_with_array_order_as_tie_breaker() {
        let services = vec![
            ServiceSpec {
                id: "c".into(),
                runtime: ServiceRuntime::Command,
                script: "node".into(),
                args: vec![],
                port: None,
                wait_for: None,
                depends_on: vec!["a".into()],
            },
            ServiceSpec {
                id: "b".into(),
                runtime: ServiceRuntime::Command,
                script: "node".into(),
                args: vec![],
                port: None,
                wait_for: None,
                depends_on: vec![],
            },
            ServiceSpec {
                id: "a".into(),
                runtime: ServiceRuntime::Command,
                script: "node".into(),
                args: vec![],
                port: None,
                wait_for: None,
                depends_on: vec![],
            },
        ];
        let order = service_order(&services).unwrap();
        let ids: Vec<&str> = order.iter().map(|&i| services[i].id.as_str()).collect();
        assert_eq!(ids, vec!["b", "a", "c"]);
    }

    #[test]
    fn rejects_path_escapes_and_absolute_scripts() {
        for path in [
            "../evil.js",
            "/abs.js",
            "C:/evil.js",
            "a/../../b",
            "a\\..\\b",
        ] {
            let mut value = base();
            value["ui"] = json!({ "type": "static", "entry": path });
            assert!(
                parse_manifest_str(&value.to_string(), None).is_err(),
                "{path}"
            );

            let mut value = base();
            value["skills"] = json!([path]);
            assert!(
                parse_manifest_str(&value.to_string(), None).is_err(),
                "{path}"
            );

            let mut value = base();
            value["scripts"] = json!({ "install": path });
            assert!(
                parse_manifest_str(&value.to_string(), None).is_err(),
                "{path}"
            );

            let mut value = base();
            value["services"] = json!([
                { "id": "web", "runtime": "node", "script": path }
            ]);
            assert!(
                parse_manifest_str(&value.to_string(), None).is_err(),
                "{path}"
            );
        }
    }

    #[test]
    fn url_ui_only_accepts_explicit_loopback_http() {
        for url in [
            "http://127.0.0.1:8080/",
            "http://127.0.0.1:9000/app?x=1",
            "http://127.0.0.1",
        ] {
            let mut value = base();
            value["ui"] = json!({ "type": "url", "entry": url });
            assert!(
                parse_manifest_str(&value.to_string(), None).is_ok(),
                "{url}"
            );
        }
        for url in [
            "https://example.com/",
            "http://localhost:8080/",
            "http://127.0.0.1.evil.com/",
            "http://127.0.0.1@evil.com/",
            "javascript:alert(1)",
        ] {
            let mut value = base();
            value["ui"] = json!({ "type": "url", "entry": url });
            assert!(
                parse_manifest_str(&value.to_string(), None).is_err(),
                "{url}"
            );
        }
    }

    #[test]
    fn host_mcp_requires_host_pty_and_ordinary_manifests_can_declare_it() {
        let mut value = base();
        value["mcp"] = json!([{ "name": "pty", "command": "host", "args": [] }]);
        let error = parse_manifest_str(&value.to_string(), None).unwrap_err();
        assert!(error.message.contains("host.pty"));

        value["host"] = json!({ "pty": false });
        assert!(parse_manifest_str(&value.to_string(), None).is_err());

        value["host"] = json!({ "pty": true });
        let parsed = parse_manifest_str(&value.to_string(), None).unwrap();
        assert!(parsed.manifest.host.pty);
        assert_eq!(parsed.manifest.mcp[0].command, "host");
    }

    #[test]
    fn multi_instance_defaults_true_and_terminal_sample_disables_it() {
        let parsed = parse_manifest_str(&base().to_string(), Some(AppChannel::Dev)).unwrap();
        assert!(parsed.manifest.multi_instance);

        let mut value = base();
        value["multiInstance"] = json!(false);
        let parsed = parse_manifest_str(&value.to_string(), Some(AppChannel::Dev)).unwrap();
        assert!(!parsed.manifest.multi_instance);

        // Any app, not just built-ins, may set the flag.
        value["multiInstance"] = json!("yes");
        assert!(parse_manifest_str(&value.to_string(), Some(AppChannel::Dev)).is_err());

        let terminal = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("built-in-apps")
            .join("terminal")
            .join("app")
            .join("app.json");
        let terminal = read_manifest_file(&terminal, Some(AppChannel::Release)).unwrap();
        assert!(!terminal.manifest.multi_instance);

        let local_models = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("built-in-apps")
            .join("local-models")
            .join("app")
            .join("app.json");
        let local_models = read_manifest_file(&local_models, Some(AppChannel::Release)).unwrap();
        assert!(
            local_models.manifest.platforms.is_empty(),
            "local-models must not restrict platforms; empty means every desktop host"
        );
        validate_host_compatibility(&local_models.manifest).unwrap();
    }

    #[test]
    fn parses_host_requirement_platform_and_hardware_fields() {
        let parsed = parse_manifest_str(&base().to_string(), Some(AppChannel::Dev)).unwrap();
        assert!(parsed.manifest.xgrass_chat_version_requirement.is_none());
        assert!(parsed.manifest.platforms.is_empty());
        assert!(parsed.manifest.hardware.is_none());

        let mut value = base();
        value["xgrassChatVersionRequirement"] = json!(">=0.1.0");
        value["platforms"] = json!(["windows", "macos", "linux"]);
        value["hardware"] = json!({
            "arch": ["x86_64", "aarch64"],
            "minMemoryMb": 512,
            "description": "optional camera note"
        });
        let parsed = parse_manifest_str(&value.to_string(), Some(AppChannel::Dev)).unwrap();
        assert_eq!(
            parsed.manifest.xgrass_chat_version_requirement.as_deref(),
            Some(">=0.1.0")
        );
        assert_eq!(parsed.manifest.platforms.len(), 3);
        let hardware = parsed.manifest.hardware.unwrap();
        assert_eq!(hardware.arch, vec!["x86_64", "aarch64"]);
        assert_eq!(hardware.min_memory_mb, Some(512));
        assert_eq!(
            hardware.description.as_deref(),
            Some("optional camera note")
        );

        let compat = parse_manifest_str(&value.to_string(), Some(AppChannel::Dev)).unwrap();
        validate_host_compatibility(&compat.manifest).unwrap();

        // Unknown fields and invalid enum/requirement values fail parsing.
        let mut bad = base();
        bad["xgrassChatVersionRequirement"] = json!("not a version requirement");
        let error = parse_manifest_str(&bad.to_string(), Some(AppChannel::Dev)).unwrap_err();
        assert_eq!(error.code, codes::INVALID_MANIFEST);
        assert!(error.message.contains("xgrassChatVersionRequirement"));

        let mut bad = base();
        bad["platforms"] = json!(["android"]);
        assert!(parse_manifest_str(&bad.to_string(), Some(AppChannel::Dev)).is_err());

        let mut bad = base();
        bad["hardware"] = json!({ "arch": ["x86_64"], "unknown": 1 });
        assert!(parse_manifest_str(&bad.to_string(), Some(AppChannel::Dev)).is_err());

        // Host checks reject unsatisfied version/platform/arch constraints.
        let mut future = base();
        future["xgrassChatVersionRequirement"] = json!(">=99.0.0");
        let parsed = parse_manifest_str(&future.to_string(), Some(AppChannel::Dev)).unwrap();
        let error = validate_host_compatibility(&parsed.manifest).unwrap_err();
        assert_eq!(error.code, codes::INVALID_MANIFEST);
        assert!(error.message.contains(">=99.0.0"));

        let other_platform = match std::env::consts::OS {
            "windows" => "linux",
            "linux" => "macos",
            _ => "windows",
        };
        let mut platform = base();
        platform["platforms"] = json!([other_platform]);
        let parsed = parse_manifest_str(&platform.to_string(), Some(AppChannel::Dev)).unwrap();
        let error = validate_host_compatibility(&parsed.manifest).unwrap_err();
        assert_eq!(error.code, codes::INVALID_MANIFEST);
        assert!(error.message.contains(other_platform));

        let mut arch = base();
        arch["hardware"] = json!({ "arch": ["definitely-not-this-arch"] });
        let parsed = parse_manifest_str(&arch.to_string(), Some(AppChannel::Dev)).unwrap();
        let error = validate_host_compatibility(&parsed.manifest).unwrap_err();
        assert_eq!(error.code, codes::INVALID_MANIFEST);
        assert!(error.message.contains("hardware.arch"));
    }

    #[test]
    fn host_capability_mcp_names_must_match_declared_kinds() {
        // browser/library/tasks capabilities default false.
        let mut value = base();
        value["mcp"] = json!([{ "name": "browser", "command": "host", "args": [] }]);
        let error = parse_manifest_str(&value.to_string(), None).unwrap_err();
        assert!(error.message.contains("host.browser"), "{}", error.message);

        value["host"] = json!({ "browser": true, "library": true });
        let parsed = parse_manifest_str(&value.to_string(), None).unwrap();
        assert!(parsed.manifest.host.browser);
        assert!(parsed.manifest.host.library);
        assert!(!parsed.manifest.host.pty);
        assert!(!parsed.manifest.host.tasks);

        // tasks requires host.tasks=true and matches the `tasks` MCP name.
        let mut tasks = base();
        tasks["mcp"] = json!([{ "name": "tasks", "command": "host", "args": [] }]);
        let error = parse_manifest_str(&tasks.to_string(), None).unwrap_err();
        assert!(error.message.contains("host.tasks"), "{}", error.message);
        tasks["host"] = json!({ "tasks": true });
        let parsed = parse_manifest_str(&tasks.to_string(), None).unwrap();
        assert!(parsed.manifest.host.tasks);
        assert!(parsed.manifest.host.any());
        assert!(parsed.manifest.host.allows(crate::host::HostKind::Tasks));
        assert!(!parsed.manifest.host.allows(crate::host::HostKind::Library));
        assert!(!parsed.manifest.host.knowledge);

        // knowledge requires host.knowledge=true and matches the `knowledge` MCP name.
        let mut knowledge = base();
        knowledge["mcp"] = json!([{ "name": "knowledge", "command": "host", "args": [] }]);
        let error = parse_manifest_str(&knowledge.to_string(), None).unwrap_err();
        assert!(
            error.message.contains("host.knowledge"),
            "{}",
            error.message
        );
        knowledge["host"] = json!({ "knowledge": true });
        let parsed = parse_manifest_str(&knowledge.to_string(), None).unwrap();
        assert!(parsed.manifest.host.knowledge);
        assert!(parsed
            .manifest
            .host
            .allows(crate::host::HostKind::Knowledge));
        assert!(!parsed.manifest.host.allows(crate::host::HostKind::Tasks));

        // schedule requires host.schedule=true and matches the `schedule` MCP name.
        let mut schedule = base();
        schedule["mcp"] = json!([{ "name": "schedule", "command": "host", "args": [] }]);
        let error = parse_manifest_str(&schedule.to_string(), None).unwrap_err();
        assert!(error.message.contains("host.schedule"), "{}", error.message);
        schedule["host"] = json!({ "schedule": true });
        let parsed = parse_manifest_str(&schedule.to_string(), None).unwrap();
        assert!(parsed.manifest.host.schedule);
        assert!(parsed.manifest.host.any());
        assert!(parsed.manifest.host.allows(crate::host::HostKind::Schedule));
        assert!(!parsed.manifest.host.allows(crate::host::HostKind::Tasks));

        let mut tts = base();
        tts["mcp"] = json!([{ "name": "tts", "command": "host", "args": [] }]);
        let error = parse_manifest_str(&tts.to_string(), None).unwrap_err();
        assert!(error.message.contains("host.tts"), "{}", error.message);
        tts["host"] = json!({ "tts": true });
        let parsed = parse_manifest_str(&tts.to_string(), None).unwrap();
        assert!(parsed.manifest.host.tts);
        assert!(parsed.manifest.host.allows(crate::host::HostKind::Tts));

        // The host MCP server name must equal the capability kind.
        for bad_name in ["svg", "host", "browser2", "pty"] {
            let mut value = base();
            value["host"] = json!({ "browser": true, "library": true });
            value["mcp"] = json!([{ "name": bad_name, "command": "host", "args": [] }]);
            let error = parse_manifest_str(&value.to_string(), None).unwrap_err();
            assert!(
                error.message.contains("host")
                    || error
                        .message
                        .contains("only pty, browser, library, tasks, knowledge, schedule and tts"),
                "{bad_name}: {}",
                error.message
            );
        }
        // Multiple host servers require each declared kind.
        let mut value = base();
        value["host"] = json!({ "browser": true, "library": true });
        value["mcp"] = json!([
            { "name": "browser", "command": "host", "args": [] },
            { "name": "library", "command": "host", "args": [] }
        ]);
        assert!(parse_manifest_str(&value.to_string(), None).is_ok());
        // pty still behaves as before.
        let mut value = base();
        value["host"] = json!({ "pty": true });
        value["mcp"] = json!([{ "name": "pty", "command": "host", "args": [] }]);
        assert!(parse_manifest_str(&value.to_string(), None).is_ok());
    }

    #[test]
    fn logo_field_is_optional_and_syntax_checked() {
        let parsed = parse_manifest_str(&base().to_string(), Some(AppChannel::Dev)).unwrap();
        assert!(parsed.manifest.logo.is_none());
        // Unset logos are not serialized.
        let serialized = serde_json::to_value(&parsed.manifest).unwrap();
        assert!(serialized.get("logo").is_none());

        for good in [
            "assets/logo.png",
            "logo.png",
            "assets/brand/Logo.PNG",
            "a/b/c/d/e/f/g/logo.Png",
            "资源/标志.png",
        ] {
            let mut value = base();
            value["logo"] = json!(good);
            let parsed = parse_manifest_str(&value.to_string(), Some(AppChannel::Dev))
                .unwrap_or_else(|error| panic!("{good}: {error}"));
            assert_eq!(parsed.manifest.logo.as_deref(), Some(good));
        }

        let long = format!("{}/logo.png", "a".repeat(200));
        let mut bad_values: Vec<String> = [
            "",
            "   ",
            "/abs/logo.png",
            "\\abs\\logo.png",
            "assets\\logo.png",
            "../logo.png",
            "assets/../logo.png",
            "assets/./logo.png",
            "./logo.png",
            "assets//logo.png",
            "assets/",
            "C:/logo.png",
            "C:logo.png",
            "assets/lo:go.png",
            "https://example.com/logo.png",
            "assets/logo.png\u{0}",
            "assets/lo\u{7}go.png",
            "assets/logo.png ",
            " assets/logo.png",
            "assets/logo.jpg",
            "assets/logo.svg",
            "assets/logo",
            "assets/logo.png.exe",
            "assets/.png",
            "a/b/c/d/e/f/g/h/logo.png",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        bad_values.push(long);
        for bad in bad_values {
            let mut value = base();
            value["logo"] = json!(bad);
            let error = parse_manifest_str(&value.to_string(), Some(AppChannel::Dev))
                .expect_err(&format!("{bad:?} must be rejected"));
            assert_eq!(error.code, codes::INVALID_MANIFEST, "{bad:?}");
            assert!(error.message.contains("logo"), "{bad:?}: {}", error.message);
        }

        // Non-string logos fail parsing; the field is camelCase-neutral.
        let mut value = base();
        value["logo"] = json!(42);
        assert!(parse_manifest_str(&value.to_string(), Some(AppChannel::Dev)).is_err());
        // `icon` keeps working next to `logo`.
        let mut value = base();
        value["icon"] = json!("👋");
        value["logo"] = json!("assets/logo.png");
        let parsed = parse_manifest_str(&value.to_string(), Some(AppChannel::Dev)).unwrap();
        assert_eq!(parsed.manifest.icon.as_deref(), Some("👋"));
    }

    #[test]
    fn protocol_version_dynamic_ports_and_http_mcp_validation() {
        let parsed = parse_manifest_str(&base().to_string(), Some(AppChannel::Dev)).unwrap();
        assert_eq!(parsed.manifest.protocol_version, 1);
        let mut future = base();
        future["protocolVersion"] = json!(2);
        let error = parse_manifest_str(&future.to_string(), None).unwrap_err();
        assert_eq!(error.code, codes::UNSUPPORTED);

        // Services without a fixed port may use waitFor and HTTP MCP.
        let mut value = base();
        value["protocolVersion"] = json!(1);
        value["capabilities"] = json!(["identity.read", "events.poll"]);
        value["services"] = json!([{
            "id": "main",
            "runtime": "node",
            "script": "server.js",
            "waitFor": { "type": "http", "path": "/health", "timeoutMs": 5000 }
        }]);
        value["mcp"] = json!([{ "name": "tools", "service": "main", "path": "/mcp" }]);
        let parsed = parse_manifest_str(&value.to_string(), None).unwrap();
        assert_eq!(parsed.manifest.mcp[0].service.as_deref(), Some("main"));
        assert!(parsed.manifest.mcp[0].is_http_mcp());

        // Both service and path are required, and command/args/env conflict.
        let mut bad = value.clone();
        bad["mcp"] = json!([{ "name": "tools", "service": "main" }]);
        assert!(parse_manifest_str(&bad.to_string(), None).is_err());
        let mut bad = value.clone();
        bad["mcp"] =
            json!([{ "name": "tools", "service": "main", "path": "/mcp", "command": "node" }]);
        assert!(parse_manifest_str(&bad.to_string(), None).is_err());
        let mut bad = value.clone();
        bad["mcp"] = json!([{ "name": "tools", "service": "missing", "path": "/mcp" }]);
        assert!(parse_manifest_str(&bad.to_string(), None).is_err());
        for path in [
            "mcp",
            "/mcp?x=1",
            "/../mcp",
            "/service/x",
            "/apps/x",
            "/internal/x",
        ] {
            let mut bad = value.clone();
            bad["mcp"] = json!([{ "name": "tools", "service": "main", "path": path }]);
            assert!(
                parse_manifest_str(&bad.to_string(), None).is_err(),
                "{path}"
            );
        }
        let mut bad = value.clone();
        bad["capabilities"] = json!(["Bad Cap"]);
        assert!(parse_manifest_str(&bad.to_string(), None).is_err());
    }

    #[test]
    fn rejects_unmanaged_mcp_servers() {
        let mut value = base();
        value["mcp"] = json!([
            { "name": "tools", "command": "node", "args": ["mcp.js"], "managed": false }
        ]);
        let error = parse_manifest_str(&value.to_string(), None).unwrap_err();
        assert!(error.message.contains("managed=false"));
        value["mcp"][0]["managed"] = json!(true);
        assert!(parse_manifest_str(&value.to_string(), None).is_ok());
    }
}
