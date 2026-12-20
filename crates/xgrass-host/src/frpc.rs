//! Managed frpc process for per-node HTTP vhost tunnels (`frp_http_v1`).
//!
//! FRP is an optional capability: a missing binary, missing local transport
//! configuration, or an offline server only lowers remote reachability and
//! never blocks local chat. The local opt-in (`frp_authorized`), Server global
//! switch, pilot allow-list and per-node Server authorization are all required.
//!
//! Security-critical details:
//! - `frpc` dials out with TLS forced and verifies the control server CA and
//!   `serverName` (configured locally, never broadcast by Server sync).
//! - The frps transport token is a local deployment secret; the per-node
//!   `xfrp_` credential only appears in plugin `metas`.
//! - The proxy is an `http` vhost targeting the dedicated loopback tunnel
//!   listener, bound to the exact Server-assigned domain.
//! - Process liveness is not readiness: Server must authenticate the probe
//!   challenge before publishing an address.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::process::{Child, Command};
use tokio::sync::Notify;

use crate::keys::constant_time_eq;
use crate::state::HostState;

pub const FRP_PROTOCOL: &str = "frp_http_v1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FrpConfig {
    #[serde(default)]
    pub protocol: Option<String>,
    pub frps_addr: String,
    pub endpoint: String,
    pub proxy_name: String,
    pub credential: String,
    pub expires_at: String,
    #[serde(default)]
    pub probe_challenge: Option<String>,
    #[serde(default)]
    pub renew_after: Option<String>,
}

impl FrpConfig {
    /// Fields that affect the rendered frpc config. Probe challenge / renewal
    /// hints can change without restarting a healthy process.
    fn process_identity(&self) -> (&str, &str, &str, &str, &str, Option<&str>) {
        (
            self.frps_addr.as_str(),
            self.endpoint.as_str(),
            self.proxy_name.as_str(),
            self.credential.as_str(),
            self.expires_at.as_str(),
            self.protocol.as_deref(),
        )
    }
}

#[derive(Debug, Clone)]
pub struct FrpTransport {
    pub token: String,
    pub ca_file: PathBuf,
    pub server_name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FrpLocalConfigFile {
    #[serde(default)]
    pub transport_token: Option<String>,
    #[serde(default)]
    pub ca_file: Option<String>,
    #[serde(default)]
    pub server_name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FrpStatus {
    pub authorized: bool,
    pub env_authorized: bool,
    pub authorized_stored: bool,
    pub running: bool,
    pub ready: bool,
    pub state: String,
    pub error: Option<String>,
    pub missing: Vec<String>,
    pub endpoint: Option<String>,
    pub proxy_name: Option<String>,
    pub expires_at: Option<String>,
    pub protocol: Option<String>,
    pub renew_after: Option<String>,
    pub binary: Option<String>,
    pub server_url: Option<String>,
    pub last_sync_at: Option<String>,
    pub last_sync_error: Option<String>,
    pub server_status: Option<String>,
}

#[derive(Debug, Clone)]
struct RuntimeStatus {
    state: String,
    error: Option<String>,
    missing: Vec<String>,
    ready: bool,
    server_status: Option<String>,
}

impl Default for RuntimeStatus {
    fn default() -> Self {
        Self {
            state: "stopped".to_string(),
            error: None,
            missing: Vec::new(),
            ready: false,
            server_status: None,
        }
    }
}

struct Running {
    child: Child,
    config_path: PathBuf,
    generation: u64,
    config: FrpConfig,
}

pub struct FrpcManager {
    running: Mutex<Option<Running>>,
    desired: Mutex<Option<FrpConfig>>,
    generation: AtomicU64,
    wake: Arc<Notify>,
    next_attempt: Mutex<Option<Instant>>,
    crash_count: Mutex<u32>,
    state: Mutex<Option<HostState>>,
    supervisor_started: Mutex<bool>,
    runtime: Mutex<RuntimeStatus>,
}

impl Default for FrpcManager {
    fn default() -> Self {
        Self {
            running: Mutex::new(None),
            desired: Mutex::new(None),
            generation: AtomicU64::new(0),
            wake: Arc::new(Notify::new()),
            next_attempt: Mutex::new(None),
            crash_count: Mutex::new(0),
            state: Mutex::new(None),
            supervisor_started: Mutex::new(false),
            runtime: Mutex::new(RuntimeStatus::default()),
        }
    }
}

impl FrpcManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Attach the process host state and start the single supervisor loop.
    pub fn attach_state(self: &Arc<Self>, state: HostState) {
        if let Ok(mut slot) = self.state.lock() {
            *slot = Some(state.clone());
        }
        let should_start = self
            .supervisor_started
            .lock()
            .map(|mut flag| {
                if *flag {
                    false
                } else {
                    *flag = true;
                    true
                }
            })
            .unwrap_or(false);
        if should_start {
            let manager = self.clone();
            tokio::spawn(async move {
                supervise(manager, state).await;
            });
        }
    }

    pub fn is_running(&self) -> bool {
        self.running
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|_| true))
            .unwrap_or(false)
    }

    pub fn has_desired(&self) -> bool {
        self.desired.lock().ok().is_some_and(|slot| slot.is_some())
    }

    fn set_runtime(&self, update: impl FnOnce(&mut RuntimeStatus)) {
        if let Ok(mut guard) = self.runtime.lock() {
            update(&mut guard);
        }
    }

    /// Replace the desired FRP config. Server readiness is informational and
    /// never inferred from process liveness.
    pub async fn apply(self: &Arc<Self>, config: Option<FrpConfig>) {
        self.apply_with_server_status(config, None, None).await;
    }

    pub async fn apply_with_server_status(
        self: &Arc<Self>,
        config: Option<FrpConfig>,
        ready: Option<bool>,
        server_status: Option<String>,
    ) {
        let state = self.state.lock().ok().and_then(|slot| slot.clone());
        let valid = config.filter(|item| {
            if !is_supported_config(item) {
                if let Some(state) = &state {
                    state.set_frp_probe_challenge(None);
                }
                self.set_runtime(|runtime| {
                    runtime.state = "unsupported".to_string();
                    runtime.error = Some(
                        "Server FRP response does not speak the required frp_http_v1 protocol"
                            .to_string(),
                    );
                    runtime.ready = false;
                    runtime.missing.clear();
                });
                return false;
            }
            true
        });
        if let (Some(state), Some(config)) = (&state, &valid) {
            state.set_frp_probe_challenge(config.probe_challenge.clone());
            state.set_frp_public_origin(endpoint_origin(&config.endpoint));
        } else if let Some(state) = &state {
            state.set_frp_probe_challenge(None);
        }
        if let Ok(mut slot) = self.desired.lock() {
            *slot = valid.clone();
        }
        if let Ok(mut slot) = self.next_attempt.lock() {
            *slot = None;
        }
        if let Ok(mut crashes) = self.crash_count.lock() {
            *crashes = 0;
        }
        self.set_runtime(|runtime| {
            if let Some(status) = server_status {
                runtime.server_status = Some(status);
            }
            if let Some(ready) = ready {
                runtime.ready = ready;
            }
            if valid.is_none() {
                runtime.ready = false;
                runtime
                    .server_status
                    .get_or_insert_with(|| "disabled".to_string());
            }
        });
        self.wake.notify_one();
    }

    /// Stop the managed process and clear the desired config.
    pub async fn stop(&self) {
        if let Ok(mut slot) = self.desired.lock() {
            *slot = None;
        }
        if let Ok(mut slot) = self.next_attempt.lock() {
            *slot = None;
        }
        let running = self.running.lock().ok().and_then(|mut slot| slot.take());
        if let Some(mut running) = running {
            running.generation = 0;
            let _ = running.child.start_kill();
            let _ = tokio::time::timeout(Duration::from_secs(3), running.child.wait()).await;
            let _ = std::fs::remove_file(&running.config_path);
        }
        if let Some(state) = self.state.lock().ok().and_then(|slot| slot.clone()) {
            state.set_frp_probe_challenge(None);
            cleanup_frp_dir(&state.data_dir.join("frp"));
        }
        self.set_runtime(|runtime| {
            runtime.state = "stopped".to_string();
            runtime.ready = false;
            runtime.error = None;
            runtime.missing.clear();
        });
        self.wake.notify_one();
    }

    pub fn status(&self, state: &HostState) -> FrpStatus {
        let config = state.store.sync_config().unwrap_or_default();
        let env_authorized = env_frp_authorized();
        let authorized_stored = config.frp_authorized;
        let authorized = env_authorized || authorized_stored;
        let desired = self.desired.lock().ok().and_then(|slot| slot.clone());
        let running = self.is_running();
        let runtime = self
            .runtime
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        let state_name = if !authorized {
            "disabled".to_string()
        } else if running {
            if runtime.ready {
                "online".to_string()
            } else {
                "waiting_ready".to_string()
            }
        } else if let Some(desired) = &desired {
            if frp_expired(desired) {
                "expired".to_string()
            } else if runtime.state != "stopped" {
                runtime.state.clone()
            } else {
                "starting".to_string()
            }
        } else {
            runtime.state.clone()
        };
        FrpStatus {
            authorized,
            env_authorized,
            authorized_stored,
            running,
            ready: runtime.ready,
            state: state_name,
            error: runtime.error.clone().or(config.last_sync_error.clone()),
            missing: runtime.missing.clone(),
            endpoint: desired.as_ref().map(|item| item.endpoint.clone()),
            proxy_name: desired.as_ref().map(|item| item.proxy_name.clone()),
            expires_at: desired.as_ref().map(|item| item.expires_at.clone()),
            protocol: desired.as_ref().and_then(|item| item.protocol.clone()),
            renew_after: desired.as_ref().and_then(|item| item.renew_after.clone()),
            binary: resolve_frpc_binary().map(|path| path.display().to_string()),
            server_url: config.server_url.clone(),
            last_sync_at: config.last_sync_at.clone(),
            last_sync_error: config.last_sync_error.clone(),
            server_status: runtime.server_status.clone(),
        }
    }
}

pub fn env_frp_authorized() -> bool {
    std::env::var("XGRASS_FRP_ENABLED")
        .map(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

pub fn is_supported_config(config: &FrpConfig) -> bool {
    if config.protocol.as_deref() != Some(FRP_PROTOCOL) {
        return false;
    }
    if config.frps_addr.trim().is_empty()
        || config.proxy_name.trim().is_empty()
        || config.credential.trim().is_empty()
        || config.endpoint.trim().is_empty()
        || frp_expired(config)
    {
        return false;
    }
    let Some(challenge) = config.probe_challenge.as_deref() else {
        return false;
    };
    if challenge.len() < 16
        || challenge.len() > 128
        || !challenge
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return false;
    }
    endpoint_origin(&config.endpoint).is_some()
}

fn endpoint_origin(endpoint: &str) -> Option<String> {
    let parsed = url::Url::parse(endpoint.trim()).ok()?;
    if parsed.scheme() != "https" {
        return None;
    }
    if parsed.username() != "" || parsed.password().is_some() {
        return None;
    }
    if parsed.path() != "/" && !parsed.path().is_empty() {
        return None;
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return None;
    }
    let host = parsed.host_str()?;
    if parsed.port().is_some() {
        return None;
    }
    Some(format!("https://{}", host.to_ascii_lowercase()))
}

async fn supervise(manager: Arc<FrpcManager>, state: HostState) {
    loop {
        if state.shutdown.is_cancelled() {
            let running = manager.running.lock().ok().and_then(|mut slot| slot.take());
            if let Some(mut running) = running {
                let _ = running.child.start_kill();
                let _ = tokio::time::timeout(Duration::from_secs(2), running.child.wait()).await;
                let _ = std::fs::remove_file(&running.config_path);
            }
            state.set_frp_probe_challenge(None);
            return;
        }
        reconcile_once(&manager, &state).await;
        tokio::select! {
            _ = manager.wake.notified() => {}
            _ = tokio::time::sleep(Duration::from_millis(400)) => {}
        }
    }
}

async fn reconcile_once(manager: &Arc<FrpcManager>, state: &HostState) {
    let desired = manager.desired.lock().ok().and_then(|slot| slot.clone());
    // Stop a mismatched, expired, revoked or unsupported process.
    let old_process: Option<Running> = {
        let mut guard = match manager.running.lock() {
            Ok(guard) => guard,
            Err(_) => return,
        };
        if let Some(running) = guard.as_ref() {
            let mismatch = match &desired {
                Some(config) => {
                    running.config.process_identity() != config.process_identity()
                        || frp_expired(config)
                        || !is_supported_config(config)
                }
                None => true,
            };
            if mismatch {
                guard.take()
            } else {
                None
            }
        } else {
            None
        }
    };
    if let Some(mut old) = old_process {
        let _ = old.child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(2), old.child.wait()).await;
        let _ = std::fs::remove_file(&old.config_path);
        manager.set_runtime(|runtime| {
            runtime.state = "stopped".to_string();
            runtime.ready = false;
        });
        return;
    }
    // Check child exit without holding the lock across an await.
    let exited = {
        let mut guard = match manager.running.lock() {
            Ok(guard) => guard,
            Err(_) => return,
        };
        if let Some(running) = guard.as_mut() {
            match running.child.try_wait() {
                Ok(Some(status)) => {
                    let mut old = guard.take().unwrap();
                    let path = old.config_path.clone();
                    let _ = old.child.start_kill();
                    let _ = &mut old;
                    let _ = std::fs::remove_file(path);
                    Some(status.to_string())
                }
                _ => None,
            }
        } else {
            None
        }
    };
    if let Some(status) = exited {
        let crashes = manager
            .crash_count
            .lock()
            .map(|mut guard| {
                *guard = guard.saturating_add(1);
                *guard
            })
            .unwrap_or(1);
        let delay = Duration::from_secs(2u64.saturating_pow(crashes.min(5)).min(60));
        if let Ok(mut slot) = manager.next_attempt.lock() {
            *slot = Some(Instant::now() + delay);
        }
        manager.set_runtime(|runtime| {
            runtime.state = "backoff".to_string();
            runtime.ready = false;
            runtime.error = Some(format!("frpc exited ({status}); retrying with backoff"));
        });
        tracing::warn!("frpc exited ({status}); retrying in {}s", delay.as_secs());
        return;
    }
    let already_running = manager.is_running();
    if already_running {
        return;
    }
    let Some(config) = desired else {
        return;
    };
    if frp_expired(&config) || !is_supported_config(&config) {
        if let Ok(mut slot) = manager.desired.lock() {
            *slot = None;
        }
        state.set_frp_probe_challenge(None);
        manager.set_runtime(|runtime| {
            runtime.state = if frp_expired(&config) {
                "expired".to_string()
            } else {
                "unsupported".to_string()
            };
            runtime.ready = false;
            runtime.error = Some(if frp_expired(&config) {
                "FRP credential expired".to_string()
            } else {
                "unsupported FRP protocol or config".to_string()
            });
        });
        return;
    }
    if let Ok(slot) = manager.next_attempt.lock() {
        if let Some(at) = *slot {
            if Instant::now() < at {
                return;
            }
        }
    }
    let Some(binary) = resolve_frpc_binary() else {
        tracing::warn!("frpc: binary not found; remote tunnel disabled (local chat unaffected)");
        manager.set_runtime(|runtime| {
            runtime.state = "error".to_string();
            runtime.ready = false;
            runtime.error = Some(
                "frpc binary not found; remote tunnel disabled (local chat unaffected)".to_string(),
            );
            runtime.missing = vec!["frpc_binary".to_string()];
        });
        if let Ok(mut slot) = manager.next_attempt.lock() {
            *slot = Some(Instant::now() + Duration::from_secs(30));
        }
        return;
    };
    let transport = match resolve_transport_config(&state.data_dir, &config) {
        Ok(transport) => transport,
        Err(missing) => {
            tracing::warn!(
                "frpc: local transport configuration incomplete ({}); remote tunnel disabled",
                missing.join(", ")
            );
            manager.set_runtime(|runtime| {
                runtime.state = "missing_config".to_string();
                runtime.ready = false;
                runtime.error = Some(format!(
                    "FRP local configuration missing: {}",
                    missing.join(", ")
                ));
                runtime.missing = missing;
            });
            if let Ok(mut slot) = manager.next_attempt.lock() {
                *slot = Some(Instant::now() + Duration::from_secs(10));
            }
            return;
        }
    };
    let tunnel_port = state
        .tunnel_port
        .lock()
        .ok()
        .and_then(|slot| *slot)
        .unwrap_or(0);
    if tunnel_port == 0 {
        manager.set_runtime(|runtime| {
            runtime.state = "error".to_string();
            runtime.ready = false;
            runtime.error = Some("dedicated tunnel listener is not ready".to_string());
        });
        if let Ok(mut slot) = manager.next_attempt.lock() {
            *slot = Some(Instant::now() + Duration::from_secs(5));
        }
        return;
    }
    let dir = state.data_dir.join("frp");
    if let Err(error) = std::fs::create_dir_all(&dir) {
        tracing::warn!("frpc: cannot create config dir: {error}");
        return;
    }
    restrict_dir(&dir);
    let generation = manager.generation.fetch_add(1, Ordering::SeqCst) + 1;
    cleanup_frp_dir(&dir);
    let config_path = dir.join(format!("frpc-{generation}.toml"));
    let body = match render_frpc_config(&config, tunnel_port, &transport) {
        Ok(body) => body,
        Err(error) => {
            tracing::warn!("frpc: cannot render config: {error}");
            manager.set_runtime(|runtime| {
                runtime.state = "error".to_string();
                runtime.ready = false;
                runtime.error = Some(format!("cannot render frpc config: {error}"));
            });
            return;
        }
    };
    if let Err(error) = write_private(&config_path, &body) {
        tracing::warn!("frpc: cannot write config: {error}");
        return;
    }
    let child = Command::new(&binary)
        .arg("-c")
        .arg(&config_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(false)
        .spawn();
    let child = match child {
        Ok(child) => child,
        Err(error) => {
            let _ = std::fs::remove_file(&config_path);
            tracing::warn!("frpc: spawn failed: {error}");
            manager.set_runtime(|runtime| {
                runtime.state = "error".to_string();
                runtime.ready = false;
                runtime.error = Some(format!("frpc spawn failed: {error}"));
            });
            if let Ok(mut slot) = manager.next_attempt.lock() {
                *slot = Some(Instant::now() + Duration::from_secs(5));
            }
            return;
        }
    };
    if let Ok(mut slot) = manager.running.lock() {
        *slot = Some(Running {
            child,
            config_path,
            generation,
            config: config.clone(),
        });
    }
    manager.set_runtime(|runtime| {
        runtime.state = "running".to_string();
        runtime.error = None;
        runtime.missing.clear();
    });
    tracing::info!("frpc: started for proxy {}", config.proxy_name);
}

fn cleanup_frp_dir(dir: &Path) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.path().extension().and_then(|v| v.to_str()) == Some("toml") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

fn frp_expired(config: &FrpConfig) -> bool {
    chrono::DateTime::parse_from_rfc3339(&config.expires_at)
        .map(|dt| dt.with_timezone(&chrono::Utc) <= chrono::Utc::now())
        .unwrap_or(true)
}

pub fn resolve_frpc_binary() -> Option<PathBuf> {
    if let Ok(value) = std::env::var("XGRASS_FRPC_PATH") {
        let path = PathBuf::from(value.trim());
        if !value.trim().is_empty() && path.is_absolute() && path.is_file() {
            return Some(path);
        }
    }
    let exe_name = if cfg!(windows) { "frpc.exe" } else { "frpc" };
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(exe_name));
            candidates.push(dir.join("resources").join(exe_name));
            candidates.push(dir.join("binaries").join(exe_name));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("src-tauri").join("binaries").join(exe_name));
        candidates.push(cwd.join("target").join("debug").join(exe_name));
        candidates.push(cwd.join("target").join("release").join(exe_name));
    }
    candidates.into_iter().find(|path| path.is_file())
}

pub fn local_config_path(data_dir: &Path) -> PathBuf {
    data_dir.join("frp-client.json")
}

pub fn load_local_config(data_dir: &Path) -> FrpLocalConfigFile {
    let path = local_config_path(data_dir);
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<FrpLocalConfigFile>(&text).ok())
        .unwrap_or_default()
}

/// Persist restricted local transport settings (token/CA/serverName). The
/// token never passes through Server sync or logs; the file is 0600.
pub fn save_local_config(data_dir: &Path, update: &FrpLocalConfigFile) -> Result<(), String> {
    std::fs::create_dir_all(data_dir).map_err(|error| error.to_string())?;
    let existing = load_local_config(data_dir);
    let next = FrpLocalConfigFile {
        transport_token: update
            .transport_token
            .clone()
            .filter(|value| !value.trim().is_empty())
            .or(existing.transport_token),
        ca_file: update
            .ca_file
            .clone()
            .filter(|value| !value.trim().is_empty())
            .or(existing.ca_file),
        server_name: update
            .server_name
            .clone()
            .filter(|value| !value.trim().is_empty())
            .or(existing.server_name),
    };
    let body = serde_json::to_string_pretty(&next).map_err(|error| error.to_string())?;
    write_private(&local_config_path(data_dir), &body)
}

pub fn save_local_ca_pem(data_dir: &Path, pem: &str) -> Result<PathBuf, String> {
    let trimmed = pem.trim();
    if trimmed.is_empty()
        || !trimmed.contains("-----BEGIN CERTIFICATE-----")
        || trimmed.len() > 512 * 1024
    {
        return Err("invalid CA certificate PEM".into());
    }
    std::fs::create_dir_all(data_dir).map_err(|error| error.to_string())?;
    let path = data_dir.join("frp-ca.pem");
    write_private(&path, &format!("{trimmed}\n"))?;
    Ok(path)
}

fn read_trimmed_file(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path)
        .map(|value| value.trim().to_string())
        .map_err(|_| format!("cannot read {}", path.display()))
}

fn resolve_transport_config(
    data_dir: &Path,
    config: &FrpConfig,
) -> Result<FrpTransport, Vec<String>> {
    let local = load_local_config(data_dir);
    let mut missing = Vec::new();
    let token = match std::env::var("XGRASS_FRP_TRANSPORT_TOKEN") {
        Ok(value) if !value.trim().is_empty() => Some(value.trim().to_string()),
        _ => match std::env::var("XGRASS_FRP_TRANSPORT_TOKEN_FILE") {
            Ok(value) if !value.trim().is_empty() => {
                match read_trimmed_file(Path::new(value.trim())) {
                    Ok(token) if !token.is_empty() => Some(token),
                    _ => {
                        missing.push("XGRASS_FRP_TRANSPORT_TOKEN_FILE".to_string());
                        None
                    }
                }
            }
            _ => local
                .transport_token
                .clone()
                .filter(|value| !value.trim().is_empty())
                .map(|value| value.trim().to_string()),
        },
    };
    if token.is_none() && !missing.contains(&"XGRASS_FRP_TRANSPORT_TOKEN_FILE".to_string()) {
        missing.push("transport_token".to_string());
    }
    let ca_candidates = [
        "XGRASS_FRP_CA_FILE",
        "XGRASS_FRPC_CA_FILE",
        "XGRASS_FRP_TRUSTED_CA_FILE",
    ];
    let mut ca_raw: Option<PathBuf> = None;
    for name in ca_candidates {
        if let Ok(value) = std::env::var(name) {
            if !value.trim().is_empty() {
                ca_raw = Some(PathBuf::from(value.trim()));
                break;
            }
        }
    }
    if ca_raw.is_none() {
        if let Some(path) = local
            .ca_file
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            ca_raw = Some(PathBuf::from(path));
        }
    }
    if ca_raw.is_none() {
        let default_ca = data_dir.join("frp-ca.pem");
        if default_ca.is_file() {
            ca_raw = Some(default_ca);
        }
    }
    let ca_file = match ca_raw {
        Some(path) if path.is_file() => Some(path),
        Some(_) => {
            missing.push("control_ca_file".to_string());
            None
        }
        None => {
            missing.push("control_ca_file".to_string());
            None
        }
    };
    let server_name = std::env::var("XGRASS_FRP_SERVER_NAME")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            local
                .server_name
                .clone()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        })
        .or_else(|| {
            config
                .frps_addr
                .rsplit_once(':')
                .map(|(host, _)| host.trim().trim_matches(['[', ']']).to_string())
                .filter(|value| !value.is_empty())
        });
    let server_name = match server_name {
        Some(name)
            if name.len() <= 253
                && !name
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control() || c == '/' || c == '\\') =>
        {
            Some(name)
        }
        _ => {
            missing.push("server_name".to_string());
            None
        }
    };
    match (token, ca_file, server_name) {
        (Some(token), Some(ca_file), Some(server_name)) if missing.is_empty() => Ok(FrpTransport {
            token,
            ca_file,
            server_name,
        }),
        _ => Err(missing),
    }
}

fn toggle_bool(value: bool) -> &'static str {
    if value {
        "true"
    } else {
        "false"
    }
}

pub fn render_frpc_config(
    config: &FrpConfig,
    tunnel_port: u16,
    transport: &FrpTransport,
) -> Result<String, String> {
    if transport.token.trim().is_empty() {
        return Err("empty transport token".into());
    }
    if transport.ca_file.as_os_str().is_empty() || !transport.ca_file.is_file() {
        return Err("control CA file is missing".into());
    }
    if transport.server_name.trim().is_empty()
        || transport
            .server_name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("invalid control serverName".into());
    }
    let (host, port) = match config.frps_addr.rsplit_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() => (host.to_string(), port.to_string()),
        _ => (config.frps_addr.clone(), "7000".to_string()),
    };
    if host.trim().is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("invalid frps address".into());
    }
    let endpoint = url::Url::parse(config.endpoint.trim()).map_err(|_| "invalid endpoint URL")?;
    if endpoint.scheme() != "https"
        || endpoint.username() != ""
        || endpoint.password().is_some()
        || endpoint.query().is_some()
        || endpoint.fragment().is_some()
        || endpoint.port().is_some()
        || !matches!(endpoint.path(), "" | "/")
    {
        return Err("endpoint must be an exact https node origin".into());
    }
    let domain = endpoint
        .host_str()
        .ok_or_else(|| "endpoint is missing a host".to_string())?
        .to_ascii_lowercase();
    let proxy_name = config.proxy_name.trim();
    if proxy_name.is_empty()
        || !domain.starts_with(&format!("{proxy_name}."))
        || domain == proxy_name
        || domain.contains('/')
        || domain.contains("..")
    {
        return Err("endpoint host must be the exact Server-assigned proxy domain".into());
    }
    if tunnel_port == 0 {
        return Err("dedicated tunnel port is not available".into());
    }
    if !is_supported_config(config) {
        return Err("FRP config is expired or unsupported".into());
    }
    Ok(format!(
        concat!(
            "serverAddr = {}\n",
            "serverPort = {}\n",
            "loginFailExit = false\n",
            "transport.protocol = \"tcp\"\n",
            "transport.tls.enable = {}\n",
            "transport.tls.trustedCaFile = {}\n",
            "transport.tls.useSystemCa = false\n",
            "transport.tls.serverName = {}\n",
            "auth.method = \"token\"\n",
            "auth.token = {}\n",
            "auth.additionalScopes = [\"HeartBeats\", \"NewWorkConns\"]\n",
            "\n",
            "[metadatas]\n",
            "xgrass_proxy = {}\n",
            "xgrass_credential = {}\n",
            "xgrass_protocol = {}\n",
            "\n",
            "[[proxies]]\n",
            "name = {}\n",
            "type = \"http\"\n",
            "localIP = \"127.0.0.1\"\n",
            "localPort = {}\n",
            "customDomains = [{}]\n",
        ),
        toml_string(&host),
        port,
        toggle_bool(true),
        toml_string(&transport.ca_file.to_string_lossy()),
        toml_string(&transport.server_name),
        toml_string(&transport.token),
        toml_string(proxy_name),
        toml_string(&config.credential),
        toml_string(FRP_PROTOCOL),
        toml_string(proxy_name),
        tunnel_port,
        toml_string(&domain),
    ))
}

pub fn probe_challenge_matches(expected: Option<&str>, provided: &str) -> bool {
    match expected {
        Some(expected) if !expected.is_empty() => constant_time_eq(expected, provided),
        _ => false,
    }
}

fn toml_string(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn write_private(path: &Path, body: &str) -> Result<(), String> {
    std::fs::write(path, body).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn restrict_dir(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_ca() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let ca = dir.path().join("ca.pem");
        std::fs::write(
            &ca,
            "-----BEGIN CERTIFICATE-----\nTEST\n-----END CERTIFICATE-----\n",
        )
        .unwrap();
        (dir, ca)
    }

    fn sample_config() -> FrpConfig {
        FrpConfig {
            protocol: Some(FRP_PROTOCOL.into()),
            frps_addr: "frps.example.com:7000".into(),
            endpoint: "https://xgrass-node-1.nodes.example.com".into(),
            proxy_name: "xgrass-node-1".into(),
            credential: "xfrp_secret\"value".into(),
            expires_at: "2099-01-01T00:00:00Z".into(),
            probe_challenge: Some("xfc_abcdefghijklmnopqrstuvwxyz".into()),
            renew_after: None,
        }
    }

    #[test]
    fn frpc_config_renders_http_vhost_tls_and_separate_secrets() {
        let (_dir, ca) = temp_ca();
        let config = sample_config();
        let transport = FrpTransport {
            token: "deploy-transport-token".into(),
            ca_file: ca,
            server_name: "frps.example.com".into(),
        };
        let rendered = render_frpc_config(&config, 4321, &transport).unwrap();
        assert!(rendered.contains("serverAddr = \"frps.example.com\""));
        assert!(rendered.contains("serverPort = 7000"));
        assert!(rendered.contains("transport.tls.enable = true"));
        assert!(rendered.contains("transport.tls.serverName = \"frps.example.com\""));
        assert!(rendered.contains("transport.tls.useSystemCa = false"));
        assert!(rendered.contains("auth.token = \"deploy-transport-token\""));
        assert!(rendered.contains("auth.additionalScopes = [\"HeartBeats\", \"NewWorkConns\"]"));
        assert!(rendered.contains("xgrass_credential = \"xfrp_secret\\\"value\""));
        assert!(rendered.contains("xgrass_protocol = \"frp_http_v1\""));
        assert!(rendered.contains("name = \"xgrass-node-1\""));
        assert!(rendered.contains("type = \"http\""));
        assert!(!rendered.contains("type = \"https\""));
        assert!(rendered.contains("localPort = 4321"));
        assert!(rendered.contains("customDomains = [\"xgrass-node-1.nodes.example.com\"]"));
        assert!(!frp_expired(&config));
    }

    #[test]
    fn frpc_config_rejects_wrong_protocol_domain_or_missing_ca() {
        let (_dir, ca) = temp_ca();
        let transport = FrpTransport {
            token: "t".into(),
            ca_file: ca,
            server_name: "frps.example.com".into(),
        };
        let mut config = sample_config();
        config.protocol = None;
        assert!(render_frpc_config(&config, 4321, &transport).is_err());
        let mut config = sample_config();
        config.endpoint = "https://other.nodes.example.com".into();
        assert!(render_frpc_config(&config, 4321, &transport).is_err());
        let mut config = sample_config();
        config.endpoint = "http://xgrass-node-1.nodes.example.com".into();
        assert!(render_frpc_config(&config, 4321, &transport).is_err());
        let mut config = sample_config();
        config.probe_challenge = None;
        assert!(render_frpc_config(&config, 4321, &transport).is_err());
        let bad_transport = FrpTransport {
            token: "t".into(),
            ca_file: _dir.path().join("missing.pem"),
            server_name: "frps.example.com".into(),
        };
        assert!(render_frpc_config(&sample_config(), 4321, &bad_transport).is_err());
    }

    #[test]
    fn probe_challenge_compare_is_exact() {
        let expected = Some("xfc_abcdefghijklmnop");
        assert!(probe_challenge_matches(expected, "xfc_abcdefghijklmnop"));
        assert!(!probe_challenge_matches(expected, "xfc_abcdefghijklmno"));
        assert!(!probe_challenge_matches(None, ""));
    }
}
