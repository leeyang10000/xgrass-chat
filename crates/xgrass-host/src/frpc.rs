//! Managed frpc process for per-node remote tunnels.
//!
//! FRP is an optional capability: a missing binary, missing config, or an
//! offline server only lowers remote reachability and never blocks local chat.
//! One supervisor task owns the child lifecycle so no recursive tasks or
//! duplicated monitors can exist.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::process::{Child, Command};
use tokio::sync::Notify;

use crate::state::HostState;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FrpConfig {
    pub frps_addr: String,
    pub endpoint: String,
    pub proxy_name: String,
    pub credential: String,
    pub expires_at: String,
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
    state: Mutex<Option<HostState>>,
    supervisor_started: Mutex<bool>,
}

impl Default for FrpcManager {
    fn default() -> Self {
        Self {
            running: Mutex::new(None),
            desired: Mutex::new(None),
            generation: AtomicU64::new(0),
            wake: Arc::new(Notify::new()),
            next_attempt: Mutex::new(None),
            state: Mutex::new(None),
            supervisor_started: Mutex::new(false),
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

    /// Replace the desired FRP config. The supervisor stops the old process
    /// and config before starting the replacement.
    pub async fn apply(self: &Arc<Self>, config: Option<FrpConfig>) {
        let valid = config.filter(|item| {
            !item.frps_addr.trim().is_empty()
                && !item.proxy_name.trim().is_empty()
                && !item.credential.trim().is_empty()
                && !item.endpoint.trim().is_empty()
                && !frp_expired(item)
        });
        if let Ok(mut slot) = self.desired.lock() {
            *slot = valid;
        }
        if let Ok(mut slot) = self.next_attempt.lock() {
            *slot = None;
        }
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
        self.wake.notify_one();
        if let Some(state) = self.state.lock().ok().and_then(|slot| slot.clone()) {
            cleanup_frp_dir(&state.data_dir.join("frp"));
        }
    }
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
    // Stop a mismatched, expired, or exited process.
    let old_process: Option<Running> = {
        let mut guard = match manager.running.lock() {
            Ok(guard) => guard,
            Err(_) => return,
        };
        if let Some(running) = guard.as_ref() {
            let mismatch = match &desired {
                Some(config) => &running.config != config || frp_expired(config),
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
                Ok(Some(_)) => {
                    let mut old = guard.take().unwrap();
                    let path = old.config_path.clone();
                    let _ = old.child.start_kill();
                    let _ = &mut old;
                    let _ = std::fs::remove_file(path);
                    true
                }
                _ => false,
            }
        } else {
            false
        }
    };
    if exited {
        if let Ok(mut slot) = manager.next_attempt.lock() {
            *slot = Some(Instant::now() + Duration::from_secs(3));
        }
        return;
    }
    let already_running = manager.is_running();
    if already_running {
        return;
    }
    let Some(config) = desired else {
        return;
    };
    if frp_expired(&config) {
        if let Ok(mut slot) = manager.desired.lock() {
            *slot = None;
        }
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
        if let Ok(mut slot) = manager.next_attempt.lock() {
            *slot = Some(Instant::now() + Duration::from_secs(30));
        }
        return;
    };
    let dir = state.data_dir.join("frp");
    if let Err(error) = std::fs::create_dir_all(&dir) {
        tracing::warn!("frpc: cannot create config dir: {error}");
        return;
    }
    restrict_dir(&dir);
    let generation = manager.generation.fetch_add(1, Ordering::SeqCst) + 1;
    cleanup_frp_dir(&dir);
    let config_path = dir.join(format!("frpc-{generation}.toml"));
    let port = state
        .port
        .lock()
        .ok()
        .and_then(|slot| *slot)
        .unwrap_or(3000);
    let body = render_frpc_config(&config, port);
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
    tracing::info!("frpc: started for proxy {}", config.proxy_name);
}

fn cleanup_frp_dir(dir: &std::path::Path) {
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
        if !value.trim().is_empty() && path.is_file() {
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

fn render_frpc_config(config: &FrpConfig, local_port: u16) -> String {
    let (host, port) = match config.frps_addr.rsplit_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() => (host.to_string(), port.to_string()),
        _ => (config.frps_addr.clone(), "7000".to_string()),
    };
    let domain = config
        .endpoint
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_string();
    format!(
        "serverAddr = {}\nserverPort = {}\nloginFailExit = false\nauth.method = \"token\"\nauth.token = {}\n\n[metadatas]\nxgrass_proxy = {}\nxgrass_credential = {}\n\n[[proxies]]\nname = {}\ntype = \"https\"\nlocalIP = \"127.0.0.1\"\nlocalPort = {}\ncustomDomains = [{}]\n",
        toml_string(&host),
        port,
        toml_string(&config.credential),
        toml_string(&config.proxy_name),
        toml_string(&config.credential),
        toml_string(&config.proxy_name),
        local_port,
        toml_string(&domain),
    )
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

fn write_private(path: &std::path::Path, body: &str) -> Result<(), String> {
    std::fs::write(path, body).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn restrict_dir(path: &std::path::Path) {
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

    #[test]
    fn frpc_config_renders_escaped_private_values() {
        let config = FrpConfig {
            frps_addr: "frps.example.com:7000".into(),
            endpoint: "https://node.example.com".into(),
            proxy_name: "xgrass-node-1".into(),
            credential: "secret\"value".into(),
            expires_at: "2099-01-01T00:00:00Z".into(),
        };
        let rendered = render_frpc_config(&config, 4321);
        assert!(rendered.contains("serverAddr = \"frps.example.com\""));
        assert!(rendered.contains("serverPort = 7000"));
        assert!(rendered.contains("name = \"xgrass-node-1\""));
        assert!(rendered.contains("localPort = 4321"));
        assert!(rendered.contains("customDomains = [\"node.example.com\"]"));
        assert!(rendered.contains("secret\\\"value"));
        assert!(!frp_expired(&config));
    }
}
