//! Optional LAN HTTPS listener + mDNS publisher controlled at runtime.
//!
//! The main listener stays on loopback HTTP for the desktop WebView; this
//! controller owns the separate LAN TLS listener (preferred port 3443, else
//! an ephemeral port) used by real phones on the same Wi-Fi. Enabling or
//! disabling it never interrupts local chat.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;

use crate::discovery::{self, MdnsPublisher};
use crate::keys::{effective_harness_name, HarnessStore};
use crate::state::HostState;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LanStatusView {
    pub enabled: bool,
    pub listening: bool,
    pub port: Option<u16>,
    pub error: Option<String>,
    pub managed_by_cli: bool,
    pub tls_ready: bool,
}

struct Inner {
    enabled: bool,
    listening: bool,
    port: Option<u16>,
    error: Option<String>,
    managed_by_cli: bool,
    publisher: Option<MdnsPublisher>,
    handle: Option<axum_server::Handle>,
    serve_task: Option<tokio::task::JoinHandle<()>>,
    origins: Vec<String>,
}

pub struct LanController {
    inner: Mutex<Inner>,
    /// Serializes start/stop transitions; never held across synchronous locks.
    op_lock: tokio::sync::Mutex<()>,
    tls_cert: Option<PathBuf>,
    tls_key: Option<PathBuf>,
    ui_dir: Option<PathBuf>,
}

impl LanController {
    pub fn new(
        tls_cert: Option<PathBuf>,
        tls_key: Option<PathBuf>,
        ui_dir: Option<PathBuf>,
        managed_by_cli: bool,
        enabled_initial: bool,
    ) -> Self {
        Self {
            inner: Mutex::new(Inner {
                enabled: enabled_initial,
                listening: false,
                port: None,
                error: None,
                managed_by_cli,
                publisher: None,
                handle: None,
                serve_task: None,
                origins: Vec::new(),
            }),
            op_lock: tokio::sync::Mutex::new(()),
            tls_cert,
            tls_key,
            ui_dir,
        }
    }

    fn lock_inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn tls_ready(&self) -> bool {
        self.tls_cert.as_ref().is_some_and(|path| path.is_file())
            && self.tls_key.as_ref().is_some_and(|path| path.is_file())
    }

    /// Main listener itself is the LAN HTTPS endpoint (`--bind 0.0.0.0`).
    /// The runtime controller only reports it; the CLI owns its lifecycle.
    pub fn mark_external_main(&self, port: u16, managed_by_cli: bool) {
        let mut inner = self.lock_inner();
        inner.enabled = true;
        inner.listening = true;
        inner.port = Some(port);
        inner.error = None;
        inner.managed_by_cli = managed_by_cli;
    }

    pub fn status_view(&self) -> LanStatusView {
        let inner = self.lock_inner();
        LanStatusView {
            enabled: inner.enabled,
            listening: inner.listening,
            port: inner.port,
            error: inner.error.clone(),
            managed_by_cli: inner.managed_by_cli,
            tls_ready: self.tls_ready(),
        }
    }

    pub fn enabled(&self) -> bool {
        self.lock_inner().enabled
    }

    pub fn is_listening(&self) -> bool {
        self.lock_inner().listening
    }

    pub fn record_start_error(&self, error: &str) {
        let mut inner = self.lock_inner();
        inner.listening = false;
        inner.port = None;
        inner.error = Some(error.to_string());
    }

    /// Start the dedicated LAN HTTPS listener + mDNS. Any existing listener is
    /// stopped first. Does not change the persisted/user `enabled` flag.
    pub async fn start(
        self: &std::sync::Arc<Self>,
        state: &HostState,
    ) -> Result<LanStatusView, String> {
        let _op = self.op_lock.lock().await;
        self.start_locked(state).await?;
        Ok(self.status_view())
    }

    /// Stop the dedicated LAN listener + mDNS without touching the main HTTP
    /// listener. Does not change the persisted/user `enabled` flag.
    pub async fn stop(
        self: &std::sync::Arc<Self>,
        state: &HostState,
    ) -> Result<LanStatusView, String> {
        let _op = self.op_lock.lock().await;
        self.stop_locked(state).await;
        Ok(self.status_view())
    }

    /// Stop listener resources during process shutdown (idempotent).
    pub async fn shutdown(self: &std::sync::Arc<Self>, state: &HostState) {
        let _op = self.op_lock.lock().await;
        self.stop_locked(state).await;
    }

    /// Explicit user toggle via local management API. Persists only after the
    /// listener is actually up; a failed start rolls back to disabled.
    pub async fn set_enabled(
        self: &std::sync::Arc<Self>,
        state: &HostState,
        enabled: bool,
    ) -> Result<LanStatusView, String> {
        let _op = self.op_lock.lock().await;
        {
            let inner = self.lock_inner();
            if inner.managed_by_cli {
                return Err(
                    "managed_by_cli: LAN access is forced by the --lan startup flag".into(),
                );
            }
        }
        if enabled {
            if !self.tls_ready() {
                return Err("lan_requires_tls: LAN access requires TLS certificate and key".into());
            }
            if let Err(error) = self.start_locked(state).await {
                {
                    let mut inner = self.lock_inner();
                    inner.enabled = false;
                }
                let _ = state.store.set_lan_enabled(false);
                return Err(error);
            }
            if let Err(error) = state.store.set_lan_enabled(true) {
                self.stop_locked(state).await;
                {
                    let mut inner = self.lock_inner();
                    inner.enabled = false;
                    inner.error = Some(error.clone());
                }
                return Err(error);
            }
            {
                let mut inner = self.lock_inner();
                inner.enabled = true;
                inner.error = None;
            }
            Ok(self.status_view())
        } else {
            self.stop_locked(state).await;
            state.store.set_lan_enabled(false)?;
            {
                let mut inner = self.lock_inner();
                inner.enabled = false;
                inner.error = None;
            }
            Ok(self.status_view())
        }
    }

    async fn start_locked(self: &std::sync::Arc<Self>, state: &HostState) -> Result<(), String> {
        // Repeated start always replaces the previous listener.
        self.stop_locked(state).await;
        let result = self.try_start(state).await;
        if let Err(error) = &result {
            let mut inner = self.lock_inner();
            inner.listening = false;
            inner.port = None;
            inner.error = Some(error.clone());
        }
        result
    }

    async fn try_start(self: &std::sync::Arc<Self>, state: &HostState) -> Result<(), String> {
        let (Some(cert), Some(key)) = (self.tls_cert.clone(), self.tls_key.clone()) else {
            return Err("lan_requires_tls: LAN access requires TLS certificate and key".into());
        };
        if !cert.is_file() || !key.is_file() {
            return Err("lan_requires_tls: TLS certificate or key file is missing".into());
        }
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let tls_config = axum_server::tls_rustls::RustlsConfig::from_pem_file(&cert, &key)
            .await
            .map_err(|error| format!("load TLS certificate/key: {error}"))?;
        let std_listener = bind_lan_tcp_listener()?;
        std_listener
            .set_nonblocking(true)
            .map_err(|error| format!("configure LAN listener: {error}"))?;
        let port = std_listener
            .local_addr()
            .map_err(|error| format!("LAN listener address: {error}"))?
            .port();

        let router = crate::router::build_router(state.clone(), self.ui_dir.clone());
        let handle = axum_server::Handle::new();
        let server = axum_server::from_tcp_rustls(std_listener, tls_config).handle(handle.clone());
        let serve_task = tokio::spawn(async move {
            if let Err(error) = server.serve(router.into_make_service()).await {
                tracing::warn!("host LAN listener stopped: {error}");
            }
        });

        let name = state
            .store
            .sync_config()
            .ok()
            .map(|config| effective_harness_name(config.harness_name.as_deref()))
            .unwrap_or_else(crate::keys::default_harness_name);
        let publisher = match discovery::publish(
            &state.harness_id,
            &name,
            port,
            IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        ) {
            Ok(publisher) => publisher,
            Err(error) => {
                handle.graceful_shutdown(Some(Duration::from_millis(200)));
                serve_task.abort();
                return Err(format!("mDNS publication failed: {error}"));
            }
        };

        let mut origins = Vec::new();
        for ip in local_lan_ipv4s() {
            let origin = format!("https://{ip}:{port}");
            state.add_own_origin(origin.clone());
            origins.push(origin);
        }
        {
            let mut own = state.own_origins.lock().unwrap_or_else(|p| p.into_inner());
            for host in ["127.0.0.1", "localhost"] {
                let origin = format!("https://{host}:{port}");
                if !own.contains(&origin) {
                    own.push(origin.clone());
                }
                origins.push(origin);
            }
        }

        {
            let mut inner = self.lock_inner();
            inner.listening = true;
            inner.port = Some(port);
            inner.error = None;
            inner.publisher = Some(publisher);
            inner.handle = Some(handle);
            inner.serve_task = Some(serve_task);
            inner.origins = origins;
        }
        tracing::info!("xgrass-harness LAN HTTPS listening on https://0.0.0.0:{port}");
        Ok(())
    }

    async fn stop_locked(self: &std::sync::Arc<Self>, state: &HostState) {
        let (publisher, handle, serve_task, origins) = {
            let mut inner = self.lock_inner();
            let taken = (
                inner.publisher.take(),
                inner.handle.take(),
                inner.serve_task.take(),
                std::mem::take(&mut inner.origins),
            );
            inner.listening = false;
            inner.port = None;
            taken
        };
        if let Some(publisher) = publisher {
            publisher.stop();
        }
        if let Some(handle) = handle {
            handle.graceful_shutdown(Some(Duration::from_secs(3)));
        }
        if let Some(mut task) = serve_task {
            if tokio::time::timeout(Duration::from_secs(4), &mut task)
                .await
                .is_err()
            {
                task.abort();
                let _ = task.await;
            }
        }
        if !origins.is_empty() {
            let mut own = state.own_origins.lock().unwrap_or_else(|p| p.into_inner());
            own.retain(|origin| !origins.contains(origin));
        }
    }
}

/// Phones remember host:port. Prefer a stable LAN HTTPS port so sidecar
/// restarts keep the same address; fall back to an ephemeral port if 3443 is busy.
pub const PREFERRED_LAN_HTTPS_PORT: u16 = 3443;

fn bind_lan_tcp_listener() -> Result<std::net::TcpListener, String> {
    let unspecified = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
    match std::net::TcpListener::bind(SocketAddr::new(unspecified, PREFERRED_LAN_HTTPS_PORT)) {
        Ok(listener) => Ok(listener),
        Err(_) => std::net::TcpListener::bind(SocketAddr::new(unspecified, 0))
            .map_err(|error| format!("bind LAN listener failed: {error}")),
    }
}

/// Non-loopback IPv4 addresses currently assigned to this machine.
pub fn local_lan_ipv4s() -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        for iface in interfaces {
            if iface.is_loopback() {
                continue;
            }
            if let IpAddr::V4(ip) = iface.ip() {
                if !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() {
                    if !out.contains(&ip) {
                        out.push(ip);
                    }
                }
            }
        }
    }
    out
}

pub fn harness_name_for_mdns(store: &HarnessStore) -> String {
    store
        .sync_config()
        .ok()
        .map(|config| effective_harness_name(config.harness_name.as_deref()))
        .unwrap_or_else(crate::keys::default_harness_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_listener_falls_back_when_preferred_port_is_busy() {
        let unspecified = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
        let hold =
            std::net::TcpListener::bind(SocketAddr::new(unspecified, PREFERRED_LAN_HTTPS_PORT));
        let listener = bind_lan_tcp_listener().expect("bind LAN port");
        let port = listener.local_addr().unwrap().port();
        assert!(port > 0);
        if hold.is_ok() {
            assert_ne!(port, PREFERRED_LAN_HTTPS_PORT);
        }
    }
}
