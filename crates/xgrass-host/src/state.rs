use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tokio::sync::{broadcast, Notify};
use tokio_util::sync::CancellationToken;

use crate::keys::{DataDirLock, HarnessStore};
use xgrass_core::ChatService;

pub const PROTOCOL_VERSION: u32 = 1;

/// Trusted relay transport context attached only inside the private relay
/// listener so handlers create Secure cookies without trusting inbound
/// forwarding headers.
#[derive(Debug, Clone)]
pub struct RelayRequestContext {
    pub secure: bool,
}

/// Which credential authenticated one HTTP request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Credential {
    /// Business API key `xg_...`. Can chat/read events/use apps, never manage keys.
    Api { key_id: String },
    /// Ephemeral `--ensure-key` bootstrap token `xgb_...`. Management only.
    Bootstrap,
    /// Local launcher management token supplied through `XGRASS_MANAGE_TOKEN`.
    Manage,
    /// Direct (loopback / LAN) access while no user-created keys exist. The
    /// protected relay default key does not lock this path. Chat, events, apps,
    /// and `POST /api/keys` only; never node management.
    Open,
}

/// Synthetic key id for app tickets issued while LAN is open.
/// Dropped as soon as an ordinary user key exists.
pub const OPEN_LAN_KEY_ID: &str = "open";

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

    /// Key id for SSE cancel registry and app tickets. Open LAN uses the
    /// synthetic `open` id so events work until a user-created key exists.
    pub fn stream_key_id(&self) -> Option<&str> {
        match self {
            Self::Api { key_id } => Some(key_id),
            Self::Open => Some(OPEN_LAN_KEY_ID),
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
    /// Dedicated loopback HTTP listener port while relay is enabled
    /// (`127.0.0.1:0`, only reachable with the per-listener random token).
    pub tunnel_port: Arc<Mutex<Option<u16>>>,
    /// Random in-memory token required on the relay listener; regenerated on
    /// every listener start and never persisted or logged.
    pub relay_listener_token: Arc<Mutex<Option<String>>>,
    /// Current Server-assigned exact node public origin (validated locally).
    pub relay_public_origin: Arc<Mutex<Option<String>>>,
    /// Exact Web origin allowed to call relayed node API routes.
    pub relay_web_origin: String,
    pub tls: bool,
    pub lan: Arc<crate::lan::LanController>,
    pub apps: Arc<crate::apps_proxy::AppSessions>,
    pub relay: Arc<crate::relay::RelayManager>,
    /// Shared loopback HTTP client for Host → AppGateway proxying. Keep-alive
    /// across every app UI/API request; never built per request.
    pub gateway_http: reqwest::Client,
    /// On-demand ffmpeg HLS packager for video attachment previews.
    pub hls: Arc<crate::hls::HlsPackager>,
    /// Embedded Android phone node (private root, strict Bearer, mobile caps).
    pub mobile: bool,
    pub embedded_root: Option<PathBuf>,
    /// Android: never allow the no-key `Open` LAN/direct credential.
    pub require_bearer: bool,
    /// LAN interface IPv4 addresses supplied by Android ConnectivityManager.
    pub lan_addresses: Arc<Mutex<Vec<std::net::Ipv4Addr>>>,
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
        origin == self.relay_web_origin || self.origins().iter().any(|allowed| allowed == origin)
    }

    pub fn notify_key_change(&self) {
        self.sync_notify.notify_one();
        let _ = &self.revoked_tx;
    }

    pub fn set_relay_listener_token(&self, token: Option<String>) {
        if let Ok(mut slot) = self.relay_listener_token.lock() {
            *slot = token;
        }
    }

    pub fn relay_listener_token(&self) -> Option<String> {
        self.relay_listener_token
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
    }

    pub fn set_relay_public_origin(&self, origin: Option<String>) {
        if let Ok(mut slot) = self.relay_public_origin.lock() {
            *slot = origin;
        }
    }

    pub fn relay_public_origin(&self) -> Option<String> {
        self.relay_public_origin
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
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

pub fn relay_web_origin_from_env() -> String {
    crate::relay::RelayManager::env_web_origin()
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
pub fn node_capabilities(
    relay_active: bool,
    lan_listening: bool,
    mobile: bool,
) -> serde_json::Value {
    let desktop_only = !mobile;
    serde_json::json!({
        "apps": desktop_only,
        "apps_remote": desktop_only,
        "attachments": true,
        "browser": desktop_only,
        "cua": mobile || cfg!(any(target_os = "windows", target_os = "macos")),
        "events": true,
        "relay": relay_active,
        "xgrass_relay_v1": true,
        "lan": lan_listening,
        "mcp": desktop_only,
        "models": true,
        "node_keys": true,
        "pty": desktop_only,
        "server_sync": true,
        "skills": true,
        "workspace": true
    })
}

#[cfg(test)]
mod tests {
    use super::{node_capabilities, Credential, OPEN_LAN_KEY_ID};

    #[test]
    fn stream_key_id_allows_open_lan_events() {
        assert_eq!(Credential::Open.key_id(), None);
        assert_eq!(Credential::Open.stream_key_id(), Some(OPEN_LAN_KEY_ID));
        assert_eq!(
            Credential::Api {
                key_id: "k1".into()
            }
            .stream_key_id(),
            Some("k1")
        );
        assert_eq!(Credential::Bootstrap.stream_key_id(), None);
        assert_eq!(Credential::Manage.stream_key_id(), None);
    }

    #[test]
    fn cua_capability_follows_platform() {
        let desktop = node_capabilities(false, false, false);
        let expected_desktop = cfg!(any(target_os = "windows", target_os = "macos"));
        assert_eq!(desktop["cua"], expected_desktop);
        let mobile = node_capabilities(false, false, true);
        assert_eq!(mobile["cua"], true);
    }
}
