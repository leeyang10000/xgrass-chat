use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tokio::sync::{broadcast, Notify};
use tokio_util::sync::CancellationToken;

use crate::keys::{DataDirLock, HarnessStore};
use xgrass_core::ChatService;

pub const PROTOCOL_VERSION: u32 = 1;

/// Which credential authenticated one HTTP request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Credential {
    /// Business API key `xg_...`. Can chat/read events/use apps, never manage keys.
    Api { key_id: String },
    /// Ephemeral `--ensure-key` bootstrap token `xgb_...`. Management only.
    Bootstrap,
    /// Local launcher management token supplied through `XGRASS_MANAGE_TOKEN`.
    Manage,
}

impl Credential {
    pub fn can_manage(&self) -> bool {
        matches!(self, Self::Bootstrap | Self::Manage)
    }

    pub fn key_id(&self) -> Option<&str> {
        match self {
            Self::Api { key_id } => Some(key_id),
            _ => None,
        }
    }
}

/// Per-key cancellation registry for long-lived streams (SSE now, Apps/WS in P6).
#[derive(Default)]
pub struct CancelRegistry {
    inner: Mutex<HashMap<String, Vec<(u64, CancellationToken)>>>,
    next_id: std::sync::atomic::AtomicU64,
}

impl CancelRegistry {
    pub fn register(self: &Arc<Self>, key_id: &str) -> (u64, CancellationToken, CancelGuard) {
        let token = CancellationToken::new();
        let id = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Ok(mut map) = self.inner.lock() {
            map.entry(key_id.to_string())
                .or_default()
                .push((id, token.clone()));
        }
        (
            id,
            token,
            CancelGuard {
                registry: Arc::clone(self),
                key_id: key_id.to_string(),
                id,
            },
        )
    }

    pub fn cancel_key(&self, key_id: &str) {
        if let Ok(mut map) = self.inner.lock() {
            if let Some(entries) = map.remove(key_id) {
                for (_, token) in entries {
                    token.cancel();
                }
            }
        }
    }

    pub fn cancel_all(&self) {
        if let Ok(mut map) = self.inner.lock() {
            for (_, entries) in map.drain() {
                for (_, token) in entries {
                    token.cancel();
                }
            }
        }
    }

    pub fn active_for(&self, key_id: &str) -> usize {
        self.inner
            .lock()
            .ok()
            .and_then(|map| map.get(key_id).map(|entries| entries.len()))
            .unwrap_or(0)
    }

    fn remove(&self, key_id: &str, id: u64) {
        if let Ok(mut map) = self.inner.lock() {
            if let Some(entries) = map.get_mut(key_id) {
                entries.retain(|(entry_id, _)| *entry_id != id);
                if entries.is_empty() {
                    map.remove(key_id);
                }
            }
        }
    }
}

pub struct CancelGuard {
    registry: Arc<CancelRegistry>,
    key_id: String,
    id: u64,
}

impl Drop for CancelGuard {
    fn drop(&mut self) {
        self.registry.remove(&self.key_id, self.id);
    }
}

#[derive(Clone)]
pub struct HostState {
    pub service: Arc<ChatService>,
    pub store: Arc<HarnessStore>,
    pub harness_id: String,
    pub bootstrap_token: Option<String>,
    pub manage_token: Option<String>,
    pub allowed_origins: Arc<Vec<String>>,
    pub own_origins: Arc<Mutex<Vec<String>>>,
    pub cancels: Arc<CancelRegistry>,
    pub revoked_tx: broadcast::Sender<String>,
    pub sync_notify: Arc<Notify>,
    pub shutdown: CancellationToken,
    pub data_dir: PathBuf,
    pub port: Arc<Mutex<Option<u16>>>,
    /// Dedicated loopback HTTP listener forwarded by frpc (`127.0.0.1:0`).
    pub tunnel_port: Arc<Mutex<Option<u16>>>,
    /// Current probe challenge delivered via authenticated Server sync.
    pub frp_probe_challenge: Arc<Mutex<Option<String>>>,
    /// Current Server-assigned public node origin (from the FRP config).
    pub frp_public_origin: Arc<Mutex<Option<String>>>,
    /// Exact Web origin allowed to call the remote node tunnel API.
    pub frp_web_origin: String,
    pub tls: bool,
    pub lan_enabled: bool,
    pub apps: Arc<crate::apps_proxy::AppSessions>,
    pub frpc: Arc<crate::frpc::FrpcManager>,
}

impl HostState {
    pub fn revision(&self) -> i64 {
        self.store.revision().unwrap_or(0)
    }

    pub fn add_own_origin(&self, origin: String) {
        if let Ok(mut origins) = self.own_origins.lock() {
            if !origins.contains(&origin) {
                origins.push(origin);
            }
        }
    }

    pub fn origins(&self) -> Vec<String> {
        let mut origins = self.allowed_origins.as_ref().clone();
        if let Ok(own) = self.own_origins.lock() {
            for origin in own.iter() {
                if !origins.contains(origin) {
                    origins.push(origin.clone());
                }
            }
        }
        origins
    }

    pub fn origin_allowed(&self, origin: &str) -> bool {
        self.origins().iter().any(|allowed| allowed == origin)
    }

    pub fn notify_key_change(&self) {
        self.sync_notify.notify_one();
        let _ = &self.revoked_tx;
    }

    pub fn set_frp_probe_challenge(&self, challenge: Option<String>) {
        if let Ok(mut slot) = self.frp_probe_challenge.lock() {
            *slot = challenge;
        }
    }

    pub fn frp_probe_challenge(&self) -> Option<String> {
        self.frp_probe_challenge
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
    }

    pub fn set_frp_public_origin(&self, origin: Option<String>) {
        if let Ok(mut slot) = self.frp_public_origin.lock() {
            *slot = origin;
        }
    }

    pub fn frp_public_origin(&self) -> Option<String> {
        self.frp_public_origin
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
    }

    pub fn frp_authorized(&self) -> bool {
        crate::frpc::env_frp_authorized()
            || self
                .store
                .sync_config()
                .map(|config| config.frp_authorized)
                .unwrap_or(false)
    }

    pub fn request_shutdown(&self) {
        self.shutdown.cancel();
    }
}

/// Keep the data-dir lock alive with the process state. The guard is dropped
/// after the server and background tasks stopped.
pub struct HostRuntimeGuard {
    pub lock: Arc<DataDirLock>,
}

/// Read allowed origins from `XGRASS_ALLOWED_ORIGINS`. Defaults only cover the
/// Tauri webview and the local Vite dev server.
pub fn frp_web_origin_from_env() -> String {
    std::env::var("XGRASS_FRP_WEB_ORIGIN")
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "https://chat.example.com".to_string())
}

pub fn allowed_origins_from_env() -> Vec<String> {
    let mut origins = vec![
        "http://tauri.localhost".to_string(),
        "https://tauri.localhost".to_string(),
        "tauri://localhost".to_string(),
        "http://127.0.0.1:1420".to_string(),
        "http://localhost:1420".to_string(),
    ];
    if let Ok(value) = std::env::var("XGRASS_ALLOWED_ORIGINS") {
        for item in value.split(',') {
            let trimmed = item.trim().trim_end_matches('/').to_string();
            if !trimmed.is_empty() && !origins.contains(&trimmed) {
                origins.push(trimmed);
            }
        }
    }
    origins
}

/// Capabilities the node declares in `GET /api/meta`.
pub fn node_capabilities(frp_enabled: bool, lan_enabled: bool) -> serde_json::Value {
    serde_json::json!({
        "apps": true,
        "apps_remote": true,
        "attachments": true,
        "browser": true,
        "cua": true,
        "events": true,
        "frp": frp_enabled,
        "frp_http_v1": true,
        "lan": lan_enabled,
        "mcp": true,
        "models": true,
        "node_keys": true,
        "pty": true,
        "server_sync": true,
        "skills": true,
        "workspace": true
    })
}
