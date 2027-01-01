//! Optional LAN HTTPS listener + mDNS publisher controlled at runtime.
//!
//! The main listener stays on loopback for the local client/WebView; this
//! controller owns the separate LAN TLS listener used by real phones on the
//! same Wi-Fi. Enabling or disabling it never interrupts local chat.
//!
//! Embedded Android: the listener only binds IPv4 addresses supplied by
//! Android's ConnectivityManager (never `0.0.0.0` or public interfaces), uses a
//! separate `lan-tls` certificate that is re-issued when addresses change, and
//! leaves mDNS publication to Kotlin NsdManager so the phone's service is
//! published exactly once.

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
    pub addresses: Vec<String>,
    pub fingerprint: Option<String>,
}

struct Inner {
    enabled: bool,
    listening: bool,
    port: Option<u16>,
    error: Option<String>,
    managed_by_cli: bool,
    publisher: Option<MdnsPublisher>,
    handles: Vec<axum_server::Handle>,
    serve_tasks: Vec<tokio::task::JoinHandle<()>>,
    origins: Vec<String>,
    addresses: Vec<String>,
    fingerprint: Option<String>,
}

pub struct LanController {
    inner: Mutex<Inner>,
    /// Serializes start/stop transitions; never held across synchronous locks.
    op_lock: tokio::sync::Mutex<()>,
    tls_cert: Option<PathBuf>,
    tls_key: Option<PathBuf>,
    ui_dir: Option<PathBuf>,
    embedded: bool,
}

impl LanController {
    pub fn new(
        tls_cert: Option<PathBuf>,
        tls_key: Option<PathBuf>,
        ui_dir: Option<PathBuf>,
        managed_by_cli: bool,
        enabled_initial: bool,
        embedded: bool,
    ) -> Self {
        Self {
            inner: Mutex::new(Inner {
                enabled: enabled_initial,
                listening: false,
                port: None,
                error: None,
                managed_by_cli,
                publisher: None,
                handles: Vec::new(),
                serve_tasks: Vec::new(),
                origins: Vec::new(),
                addresses: Vec::new(),
                fingerprint: None,
            }),
            op_lock: tokio::sync::Mutex::new(()),
            tls_cert,
            tls_key,
            ui_dir,
            embedded,
        }
    }

    fn lock_inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn tls_ready(&self) -> bool {
        if self.embedded {
            return true;
        }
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
            addresses: inner.addresses.clone(),
            fingerprint: inner.fingerprint.clone(),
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
        inner.addresses.clear();
    }

    /// Android network change: update the local interface addresses and
    /// rebuild/stop the LAN listener so it never stays bound to a stale or
    /// public interface. Empty means network lost.
    pub async fn refresh_addresses(
        self: &std::sync::Arc<Self>,
        state: &HostState,
        ips: Vec<Ipv4Addr>,
    ) -> Result<LanStatusView, String> {
        let _op = self.op_lock.lock().await;
        if let Ok(mut slot) = state.lan_addresses.lock() {
            *slot = ips.clone();
        }
        if !self.embedded {
            return Ok(self.status_view());
        }
        if ips.is_empty() {
            self.stop_locked(state).await;
            {
                let mut inner = self.lock_inner();
                inner.error = Some("network_unavailable: no LAN IPv4 address".into());
                inner.addresses.clear();
                inner.fingerprint = None;
            }
            return Ok(self.status_view());
        }
        let enabled = self.enabled();
        if enabled {
            if let Err(error) = self.start_locked(state).await {
                return Ok(self.status_view_with_error(error));
            }
        }
        Ok(self.status_view())
    }

    fn status_view_with_error(&self, _error: String) -> LanStatusView {
        self.status_view()
    }

    /// Start the dedicated LAN HTTPS listener. Any existing listener is
    /// stopped first. Does not change the persisted/user `enabled` flag.
    pub async fn start(
        self: &std::sync::Arc<Self>,
        state: &HostState,
    ) -> Result<LanStatusView, String> {
        let _op = self.op_lock.lock().await;
        self.start_locked(state).await?;
        Ok(self.status_view())
    }

    /// Stop the dedicated LAN listener without touching the main HTTP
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
            inner.addresses.clear();
            inner.fingerprint = None;
        }
        result
    }

    async fn try_start(self: &std::sync::Arc<Self>, state: &HostState) -> Result<(), String> {
        let embedded_ips: Vec<Ipv4Addr> = if self.embedded {
            state
                .lan_addresses
                .lock()
                .map(|ips| ips.clone())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let (cert, key) = if self.embedded {
            if embedded_ips.is_empty() {
                return Err(
                    "network_unavailable: enable Wi-Fi or Ethernet with a LAN IPv4 address".into(),
                );
            }
            let root = state
                .embedded_root
                .clone()
                .ok_or_else(|| "embedded root missing".to_string())?;
            crate::lan_cert::ensure_lan_tls(
                &root.join(crate::lan_cert::LAN_CERT_DIR),
                &embedded_ips,
            )?
        } else {
            let (Some(cert), Some(key)) = (self.tls_cert.clone(), self.tls_key.clone()) else {
                return Err("lan_requires_tls: LAN access requires TLS certificate and key".into());
            };
            if !cert.is_file() || !key.is_file() {
                return Err("lan_requires_tls: TLS certificate or key file is missing".into());
            }
            (cert, key)
        };
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let tls_config = axum_server::tls_rustls::RustlsConfig::from_pem_file(&cert, &key)
            .await
            .map_err(|error| format!("load TLS certificate/key: {error}"))?;
        let router = crate::router::build_lan_router(state.clone(), self.ui_dir.clone());

        let mut handles = Vec::new();
        let mut serve_tasks = Vec::new();
        let port;
        if self.embedded {
            let first = embedded_ips[0];
            let (first_listener, chosen_port) = match bind_ip_port(first, PREFERRED_LAN_HTTPS_PORT)
            {
                Ok(listener) => {
                    let port = listener
                        .local_addr()
                        .map_err(|error| format!("LAN listener address: {error}"))?
                        .port();
                    (listener, port)
                }
                Err(_) => {
                    let listener = bind_ip_port(first, 0)
                        .map_err(|error| format!("bind LAN {first}: {error}"))?;
                    let port = listener
                        .local_addr()
                        .map_err(|error| format!("LAN listener address: {error}"))?
                        .port();
                    (listener, port)
                }
            };
            port = chosen_port;
            let mut listeners = vec![first_listener];
            for ip in embedded_ips.iter().skip(1) {
                let listener = bind_ip_port(*ip, port)
                    .map_err(|error| format!("bind LAN {ip}:{port}: {error}"))?;
                listeners.push(listener);
            }
            for listener in listeners {
                listener
                    .set_nonblocking(true)
                    .map_err(|error| format!("configure LAN listener: {error}"))?;
                let handle = axum_server::Handle::new();
                let server = axum_server::from_tcp_rustls(listener, tls_config.clone())
                    .handle(handle.clone());
                let router = router.clone();
                let task = tokio::spawn(async move {
                    if let Err(error) = server.serve(router.into_make_service()).await {
                        tracing::warn!("host LAN listener stopped: {error}");
                    }
                });
                handles.push(handle);
                serve_tasks.push(task);
            }
        } else {
            let std_listener = bind_lan_tcp_listener()?;
            std_listener
                .set_nonblocking(true)
                .map_err(|error| format!("configure LAN listener: {error}"))?;
            port = std_listener
                .local_addr()
                .map_err(|error| format!("LAN listener address: {error}"))?
                .port();
            let handle = axum_server::Handle::new();
            let server =
                axum_server::from_tcp_rustls(std_listener, tls_config).handle(handle.clone());
            let task = tokio::spawn(async move {
                if let Err(error) = server.serve(router.into_make_service()).await {
                    tracing::warn!("host LAN listener stopped: {error}");
                }
            });
            handles.push(handle);
            serve_tasks.push(task);
        }

        let publisher = if self.embedded {
            // Kotlin NsdManager publishes the single _xgrass-harness._tcp
            // service using the address/port from this status.
            None
        } else {
            let name = state
                .store
                .sync_config()
                .ok()
                .map(|config| effective_harness_name(config.harness_name.as_deref()))
                .unwrap_or_else(crate::keys::default_harness_name);
            match discovery::publish(
                &state.harness_id,
                &name,
                port,
                IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            ) {
                Ok(publisher) => Some(publisher),
                Err(error) => {
                    for handle in &handles {
                        handle.graceful_shutdown(Some(Duration::from_millis(200)));
                    }
                    for task in serve_tasks {
                        task.abort();
                    }
                    return Err(format!("mDNS publication failed: {error}"));
                }
            }
        };

        let mut origins = Vec::new();
        if self.embedded {
            for ip in &embedded_ips {
                let origin = format!("https://{ip}:{port}");
                state.add_own_origin(origin.clone());
                origins.push(origin);
            }
        } else {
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
        }
        let addresses: Vec<String> = if self.embedded {
            embedded_ips.iter().map(ToString::to_string).collect()
        } else {
            local_lan_ipv4s().iter().map(ToString::to_string).collect()
        };
        let fingerprint = if self.embedded {
            Some(crate::lan_cert::certificate_fingerprint(&cert)?)
        } else {
            None
        };

        {
            let mut inner = self.lock_inner();
            inner.listening = true;
            inner.port = Some(port);
            inner.error = None;
            inner.publisher = publisher;
            inner.handles = handles;
            inner.serve_tasks = serve_tasks;
            inner.origins = origins;
            inner.addresses = addresses;
            inner.fingerprint = fingerprint;
        }
        if self.embedded {
            let addr_list = embedded_ips
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            tracing::info!("xgrass-harness LAN HTTPS listening on {addr_list}:{port}");
        } else {
            tracing::info!("xgrass-harness LAN HTTPS listening on https://0.0.0.0:{port}");
        }
        Ok(())
    }

    async fn stop_locked(self: &std::sync::Arc<Self>, state: &HostState) {
        let (publisher, handles, serve_tasks, origins) = {
            let mut inner = self.lock_inner();
            let taken = (
                inner.publisher.take(),
                std::mem::take(&mut inner.handles),
                std::mem::take(&mut inner.serve_tasks),
                std::mem::take(&mut inner.origins),
            );
            inner.listening = false;
            inner.port = None;
            inner.addresses.clear();
            inner.fingerprint = None;
            taken
        };
        if let Some(publisher) = publisher {
            publisher.stop();
        }
        for handle in handles {
            handle.graceful_shutdown(Some(Duration::from_secs(3)));
        }
        for mut task in serve_tasks {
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

fn bind_ip_port(ip: Ipv4Addr, port: u16) -> std::io::Result<std::net::TcpListener> {
    std::net::TcpListener::bind(SocketAddr::new(IpAddr::V4(ip), port))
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
