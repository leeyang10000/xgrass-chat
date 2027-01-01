//! Xgrass Harness host: the single process that owns a data directory's
//! `ChatService`, exposes the authenticated HTTP/SSE data plane and manages
//! node API keys.

pub mod apps_proxy;
pub mod auth;
pub mod cues;
pub mod danmaku_box;
pub mod discovery;
pub mod hls;
pub mod keys;
pub mod lan;
pub mod lan_cert;
pub mod notify;
pub mod relay;
pub mod router;
pub mod state;
pub mod sync;

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, Notify};
use tokio_util::sync::CancellationToken;
use xgrass_core::{ChatService, Config};

use crate::apps_proxy::AppSessions;
use crate::keys::{effective_harness_name, DataDirLock, HarnessStore};
use crate::lan::LanController;
use crate::relay::RelayManager;
use crate::state::{allowed_origins_from_env, HostState, PROTOCOL_VERSION};

/// Embedded Android node configuration. `manage_token` is a private in-memory
/// credential supplied by Kotlin; it is never logged or included in `ReadyInfo`.
#[derive(Clone, Default)]
pub struct EmbeddedOptions {
    /// Private `noBackupFilesDir` child that holds all node data.
    pub root_dir: PathBuf,
    /// Random local management token (private channel, never persisted).
    pub manage_token: String,
    /// Initial LAN interface IPv4 addresses from ConnectivityManager.
    pub lan_addresses: Vec<IpAddr>,
    /// Optional relay web origin / trusted node suffix from build config.
    pub relay_web_origin: Option<String>,
    pub relay_node_suffix: Option<String>,
}

impl std::fmt::Debug for EmbeddedOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EmbeddedOptions")
            .field("root_dir", &self.root_dir)
            .field("manage_token", &"<redacted>")
            .field("lan_addresses", &self.lan_addresses)
            .finish()
    }
}

#[derive(Debug, Clone, Default)]
pub struct HostOptions {
    /// `--port` (highest precedence). `None` falls back to
    /// `XGRASS_HARNESS_PORT`, then `PORT`/`XGRASS_PORT`, then 3000.
    pub port: Option<u16>,
    /// `--bind` explicit host or host:port.
    pub bind: Option<String>,
    /// `--lan` explicitly opt into LAN binding (requires TLS cert/key).
    pub lan: bool,
    pub tls_cert: Option<PathBuf>,
    pub tls_key: Option<PathBuf>,
    pub ui_dir: Option<PathBuf>,
    /// `--ensure-key`: local parent handshake on stdout.
    pub ensure_key: bool,
    /// Read parent pipe commands on stdin; EOF triggers graceful shutdown.
    pub pipe_shutdown: bool,
    /// Explicit local management credential (from a parent process env).
    pub manage_token: Option<String>,
    /// Embedded Android node mode (explicit private paths, local HTTPS,
    /// strict Bearer auth, mobile capability policy).
    pub embedded: Option<EmbeddedOptions>,
}

#[derive(Debug, Clone)]
pub struct ResolvedOptions {
    pub config: Config,
    pub port: u16,
    pub bind: SocketAddr,
    /// CLI/deployment requests LAN discovery (`--lan` or non-loopback bind).
    pub lan_enabled: bool,
    /// LAN is forced by startup flags and cannot be toggled from the UI.
    pub lan_managed_by_cli: bool,
    /// The main listener itself must speak TLS (non-loopback bind or embedded).
    pub main_tls: bool,
    pub tls_cert: Option<PathBuf>,
    pub tls_key: Option<PathBuf>,
    pub ui_dir: Option<PathBuf>,
    pub ensure_key: bool,
    pub pipe_shutdown: bool,
    pub manage_token: Option<String>,
    pub embedded: Option<EmbeddedOptions>,
}

pub fn resolve_port(cli_port: Option<u16>, config_port: u16) -> Result<u16, String> {
    if let Some(port) = cli_port {
        return Ok(port);
    }
    if let Ok(value) = std::env::var("XGRASS_HARNESS_PORT") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return trimmed
                .parse::<u16>()
                .map_err(|_| format!("invalid XGRASS_HARNESS_PORT: {trimmed}"));
        }
    }
    Ok(config_port)
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub fn resolve_options(options: HostOptions) -> Result<ResolvedOptions, String> {
    if let Some(embedded) = options.embedded.clone() {
        if embedded.manage_token.trim().is_empty() {
            return Err("embedded_manage_token_missing: local management token is required".into());
        }
        if embedded.root_dir.as_os_str().is_empty() {
            return Err("embedded_root_missing: private node root is required".into());
        }
        let mut config = Config::for_embedded_root(&embedded.root_dir)?;
        config.adopt_writable_data_dir()?;
        config.port = 0;
        return Ok(ResolvedOptions {
            config,
            port: 0,
            bind: SocketAddr::new(IpAddr::from([127, 0, 0, 1]), 0),
            lan_enabled: false,
            lan_managed_by_cli: false,
            main_tls: true,
            tls_cert: None,
            tls_key: None,
            ui_dir: None,
            ensure_key: false,
            pipe_shutdown: false,
            manage_token: Some(embedded.manage_token.clone()),
            embedded: Some(embedded),
        });
    }
    let mut config = Config::from_env()?;
    config.adopt_writable_data_dir()?;
    let port = resolve_port(options.port, config.port)?;
    config.port = port;

    let bind_raw = options.bind.clone().or_else(|| {
        if options.lan {
            std::env::var("XGRASS_LAN_BIND")
                .ok()
                .filter(|v| !v.trim().is_empty())
        } else {
            std::env::var("XGRASS_BIND")
                .ok()
                .filter(|v| !v.trim().is_empty())
        }
    });
    let bind: SocketAddr = match bind_raw {
        Some(raw) => {
            let trimmed = raw.trim();
            if let Ok(addr) = trimmed.parse::<SocketAddr>() {
                addr
            } else {
                let ip: IpAddr = trimmed
                    .parse()
                    .map_err(|_| format!("invalid bind address: {trimmed}"))?;
                SocketAddr::new(ip, port)
            }
        }
        None => SocketAddr::new(IpAddr::from([127, 0, 0, 1]), port),
    };
    let loopback = match bind.ip() {
        IpAddr::V4(ip) => ip.is_loopback(),
        IpAddr::V6(ip) => ip.is_loopback(),
    };
    let lan_enabled = options.lan || !loopback;
    let main_tls = !loopback;
    let lan_managed_by_cli = options.lan || !loopback;
    let tls_cert = options
        .tls_cert
        .clone()
        .or_else(|| env_path("XGRASS_TLS_CERT"));
    let tls_key = options
        .tls_key
        .clone()
        .or_else(|| env_path("XGRASS_TLS_KEY"));
    if lan_enabled && (tls_cert.is_none() || tls_key.is_none()) {
        return Err(
            "lan_requires_tls: LAN binding requires XGRASS_TLS_CERT and XGRASS_TLS_KEY".into(),
        );
    }
    if tls_cert.is_some() != tls_key.is_some() {
        return Err("XGRASS_TLS_CERT and XGRASS_TLS_KEY must be provided together".into());
    }
    if let Some(path) = &tls_cert {
        if !path.is_file() {
            return Err(format!("TLS certificate not found: {}", path.display()));
        }
    }
    if let Some(path) = &tls_key {
        if !path.is_file() {
            return Err(format!("TLS key not found: {}", path.display()));
        }
    }
    let manage_token = options.manage_token.clone().or_else(|| {
        std::env::var("XGRASS_MANAGE_TOKEN")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .map(|value| value.trim().to_string())
    });
    Ok(ResolvedOptions {
        config,
        port,
        bind,
        lan_enabled,
        lan_managed_by_cli,
        main_tls,
        tls_cert,
        tls_key,
        ui_dir: options.ui_dir,
        ensure_key: options.ensure_key,
        pipe_shutdown: options.pipe_shutdown || options.ensure_key,
        manage_token,
        embedded: None,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReadyInfo {
    pub protocol_version: u32,
    pub harness_id: String,
    pub port: u16,
    pub token: String,
    pub token_kind: String,
}

pub struct RunningHost {
    pub state: HostState,
    pub port: u16,
    pub tls: bool,
    pub ready: Option<ReadyInfo>,
    serve_task: tokio::task::JoinHandle<()>,
    lock: Arc<DataDirLock>,
    mdns: Mutex<Option<discovery::MdnsPublisher>>,
}

impl RunningHost {
    /// Local origin (`https://127.0.0.1:<port>` for embedded Android).
    pub fn origin(&self) -> String {
        let scheme = if self.tls { "https" } else { "http" };
        format!("{scheme}://127.0.0.1:{}", self.port)
    }

    /// Trigger graceful shutdown, wait for the listener, close capabilities and
    /// release the data-directory lock. Idempotent.
    pub async fn shutdown(self) {
        self.state.request_shutdown();
        self.state.relay.cancel_current();
        self.state.cancels.cancel_all();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(5), self.serve_task).await;
        self.state.lan.shutdown(&self.state).await;
        self.state.set_relay_public_origin(None);
        self.state.set_relay_listener_token(None);
        if let Ok(mut slot) = self.state.tunnel_port.lock() {
            *slot = None;
        }
        if let Ok(mut slot) = self.mdns.lock() {
            if let Some(publisher) = slot.take() {
                publisher.stop();
            }
        }
        self.state.service.shutdown_capabilities().await;
        drop(self.lock);
    }
}

/// Start the host, bind the listener, and return once the server, lock,
/// migrations and `ChatService` are all ready.
pub async fn start_host(options: HostOptions) -> Result<RunningHost, String> {
    start_host_with_default_key(options, None).await
}

async fn start_host_with_default_key(
    options: HostOptions,
    default_key: Option<std::ffi::OsString>,
) -> Result<RunningHost, String> {
    let resolved = resolve_options(options)?;
    let data_dir = resolved.config.data_dir.clone();
    let lock = Arc::new(DataDirLock::acquire(&data_dir)?);
    let store = Arc::new(HarnessStore::open_with_default_key(
        &data_dir,
        default_key.as_deref(),
    )?);
    drop(default_key);
    store.ensure_default_harness_name()?;
    let harness_id = store.harness_id()?;

    match sync::configured_login_env()? {
        sync::LoginEnv::Absent => {}
        sync::LoginEnv::Incomplete(message) => return Err(message),
        sync::LoginEnv::Ready {
            url,
            email,
            password,
        } => {
            sync::login_with_store_inner(store.as_ref(), &url, &email, &password, None).await?;
        }
    }

    let embedded = resolved.embedded.clone();
    let mobile = embedded.is_some();
    if let Some(options) = embedded.as_ref() {
        if let Some(web_origin) = options.relay_web_origin.as_deref() {
            let trimmed = web_origin.trim().trim_end_matches('/');
            if !trimmed.is_empty() {
                std::env::set_var("XGRASS_RELAY_WEB_ORIGIN", trimmed);
            }
        }
        if let Some(suffix) = options.relay_node_suffix.as_deref() {
            let trimmed = suffix.trim().trim_matches('.');
            if !trimmed.is_empty() {
                std::env::set_var("XGRASS_RELAY_NODE_DOMAIN_SUFFIX", trimmed);
            }
        }
    }
    let embedded_business_token = if mobile {
        Some(ensure_embedded_business_token(store.as_ref())?)
    } else {
        None
    };
    let ensure_token = if resolved.ensure_key {
        Some((store.token_for_ensure_key()?, "api".to_string()))
    } else {
        embedded_business_token.map(|token| (token, "api".to_string()))
    };

    let service = if mobile {
        // Embedded Android registers its accessibility backend through the
        // process-wide mobile control registry before starting the host.
        ChatService::new(resolved.config).await?
    } else {
        ChatService::new(resolved.config).await?
    };
    service.start();
    let service = Arc::new(service);

    let (revoked_tx, _) = broadcast::channel::<String>(64);
    let apps = Arc::new(AppSessions::new());
    let relay = Arc::new(RelayManager::new());
    let bind_is_loopback = resolved.bind.ip().is_loopback();
    let persisted_lan_enabled = if !bind_is_loopback {
        false
    } else if mobile {
        false
    } else {
        store
            .sync_config()
            .map(|config| config.lan_enabled)
            .unwrap_or(false)
    };
    let lan = Arc::new(LanController::new(
        resolved.tls_cert.clone(),
        resolved.tls_key.clone(),
        resolved.ui_dir.clone(),
        resolved.lan_managed_by_cli,
        resolved.lan_managed_by_cli || persisted_lan_enabled,
        mobile,
    ));
    let lan_addresses = embedded
        .as_ref()
        .map(|options| {
            options
                .lan_addresses
                .iter()
                .filter_map(|ip| match ip {
                    IpAddr::V4(v4) => Some(*v4),
                    IpAddr::V6(_) => None,
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let relay_web_origin = embedded
        .as_ref()
        .and_then(|options| options.relay_web_origin.clone())
        .unwrap_or_else(state::relay_web_origin_from_env);
    let shutdown = CancellationToken::new();
    let state = HostState {
        service,
        store,
        harness_id: harness_id.clone(),
        bootstrap_token: None,
        manage_token: resolved.manage_token.clone(),
        allowed_origins: Arc::new(allowed_origins_from_env()),
        own_origins: Arc::new(Mutex::new(Vec::new())),
        cancels: Arc::new(state::CancelRegistry::default()),
        revoked_tx,
        sync_notify: Arc::new(Notify::new()),
        shutdown: shutdown.clone(),
        data_dir: data_dir.clone(),
        port: Arc::new(Mutex::new(None)),
        tunnel_port: Arc::new(Mutex::new(None)),
        relay_listener_token: Arc::new(Mutex::new(None)),
        relay_public_origin: Arc::new(Mutex::new(None)),
        relay_web_origin,
        tls: resolved.main_tls,
        lan: lan.clone(),
        apps,
        relay: relay.clone(),
        gateway_http: crate::apps_proxy::loopback_http_client()
            .map_err(|error| format!("app gateway HTTP client: {error}"))?,
        hls: Arc::new(crate::hls::HlsPackager::new(data_dir.clone(), shutdown)),
        mobile,
        embedded_root: embedded.as_ref().map(|options| options.root_dir.clone()),
        require_bearer: mobile,
        lan_addresses: Arc::new(Mutex::new(lan_addresses)),
    };

    // Bind before announcing readiness. A port conflict is a startup error.
    let std_listener = std::net::TcpListener::bind(resolved.bind)
        .map_err(|error| format!("cannot bind {}: {error}", resolved.bind))?;
    std_listener
        .set_nonblocking(true)
        .map_err(|error| format!("configure listener: {error}"))?;
    let local_addr = std_listener
        .local_addr()
        .map_err(|error| format!("listener address: {error}"))?;
    let port = local_addr.port();
    if let Ok(mut slot) = state.port.lock() {
        *slot = Some(port);
    }
    let scheme = if state.tls { "https" } else { "http" };
    state.add_own_origin(format!("{scheme}://127.0.0.1:{port}"));
    state.add_own_origin(format!("{scheme}://localhost:{port}"));
    if !local_addr.ip().is_unspecified() {
        state.add_own_origin(format!("{scheme}://{}:{port}", local_addr.ip()));
    }

    // Loopback main listener is plain HTTP for the desktop WebView unless the
    // node is embedded Android (local HTTPS with a separate stable cert).
    // TLS files only feed the optional LAN HTTPS listener; a non-loopback main
    // bind keeps the single-port HTTPS behavior (`--bind 0.0.0.0`).
    if !bind_is_loopback && resolved.main_tls {
        lan.mark_external_main(port, true);
    } else if resolved.lan_managed_by_cli {
        lan.start(&state).await?;
    } else if persisted_lan_enabled && lan.tls_ready() {
        if let Err(error) = lan.start(&state).await {
            tracing::warn!("LAN restore failed: {error}");
        }
    }

    let router = router::build_router(state.clone(), resolved.ui_dir.clone());
    let shutdown_token = state.shutdown.clone();

    let main_tls_files: Option<(PathBuf, PathBuf)> = if mobile {
        let root = embedded
            .as_ref()
            .map(|options| options.root_dir.clone())
            .ok_or_else(|| "embedded root missing".to_string())?;
        Some(crate::lan_cert::ensure_local_tls(
            &root.join(crate::lan_cert::LOCAL_CERT_DIR),
        )?)
    } else {
        resolved.tls_cert.clone().zip(resolved.tls_key.clone())
    };
    let tls_config = if resolved.main_tls {
        if let Some((cert, key)) = main_tls_files.as_ref() {
            // Workspace features enable both rustls providers (axum-server pulls in
            // aws-lc-rs, reqwest pulls in ring); install one explicitly so TLS
            // listeners do not panic on the process-level provider lookup.
            let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
            let config = axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key)
                .await
                .map_err(|error| format!("load TLS certificate/key: {error}"))?;
            Some(config)
        } else {
            None
        }
    } else {
        None
    };

    let handle = axum_server::Handle::new();
    let shutdown_handle = handle.clone();
    let serve_task = if let Some(tls_config) = tls_config {
        let server = axum_server::from_tcp_rustls(std_listener, tls_config).handle(handle);
        tokio::spawn(async move {
            tokio::spawn(async move {
                shutdown_token.cancelled().await;
                shutdown_handle.graceful_shutdown(Some(std::time::Duration::from_secs(3)));
            });
            if let Err(error) = server.serve(router.into_make_service()).await {
                tracing::warn!("harness server stopped: {error}");
            }
        })
    } else {
        let server = axum_server::from_tcp(std_listener).handle(handle);
        tokio::spawn(async move {
            tokio::spawn(async move {
                shutdown_token.cancelled().await;
                shutdown_handle.graceful_shutdown(Some(std::time::Duration::from_secs(3)));
            });
            if let Err(error) = server.serve(router.into_make_service()).await {
                tracing::warn!("harness server stopped: {error}");
            }
        })
    };

    apps_proxy::spawn_revocation_listener(state.clone());
    sync::spawn_sync_loop(state.clone());
    sync::spawn_health_loop(state.clone());
    notify::spawn_notify_loop(state.clone());
    relay.attach_state(state.clone());

    let mdns_publisher = if resolved.main_tls && !mobile {
        let name = state
            .store
            .sync_config()
            .ok()
            .map(|config| effective_harness_name(config.harness_name.as_deref()))
            .unwrap_or_else(crate::keys::default_harness_name);
        let advertise_ip = local_addr.ip();
        match discovery::publish(&harness_id, &name, port, advertise_ip) {
            Ok(publisher) => Some(publisher),
            Err(error) => {
                tracing::warn!("mDNS publication skipped: {error}");
                None
            }
        }
    } else {
        None
    };

    let ready = ensure_token.map(|(token, kind)| ReadyInfo {
        protocol_version: PROTOCOL_VERSION,
        harness_id: harness_id.clone(),
        port,
        token,
        token_kind: kind,
    });
    if mobile {
        state.add_own_origin(format!("https://127.0.0.1:{port}"));
    }

    tracing::info!(
        "xgrass-harness {} listening on {scheme}://{}:{} (protocol {PROTOCOL_VERSION})",
        harness_id,
        local_addr.ip(),
        port
    );

    Ok(RunningHost {
        state,
        port,
        tls: resolved.main_tls,
        ready,
        serve_task,
        lock,
        mdns: Mutex::new(mdns_publisher),
    })
}

/// Dedicated business API key for the embedded Android local client. Reused
/// across restarts (decrypted from the node store) so history and keys stay
/// stable. Never exposed in LAN key listings or management output.
fn ensure_embedded_business_token(store: &HarnessStore) -> Result<String, String> {
    let (_, keys) = store.list_keys()?;
    if let Some(existing) = keys
        .iter()
        .find(|key| !key.is_default && key.revoked_at.is_none() && key.name == "Android Local")
    {
        if let Ok(token) = store.decrypt_key_token(&existing.id) {
            if !token.trim().is_empty() {
                return Ok(token);
            }
        }
    }
    let created = store.create_key("Android Local", None)?;
    Ok(created.token)
}

/// Wait for Ctrl+C, shutdown token, or an optional parent pipe.
pub fn install_shutdown_signals(state: &HostState, pipe_shutdown: bool) {
    let token = state.shutdown.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        token.cancel();
    });
    if pipe_shutdown {
        let token = state.shutdown.clone();
        tokio::spawn(async move {
            use tokio::io::AsyncBufReadExt;
            let stdin = tokio::io::stdin();
            let mut reader = tokio::io::BufReader::new(stdin).lines();
            loop {
                match reader.next_line().await {
                    Ok(Some(line)) => {
                        let command = line.trim();
                        if command.eq_ignore_ascii_case("shutdown")
                            || command.eq_ignore_ascii_case("stop")
                        {
                            token.cancel();
                            break;
                        }
                    }
                    // Parent pipe closed or crashed: exit rather than orphan.
                    Ok(None) | Err(_) => {
                        token.cancel();
                        break;
                    }
                }
            }
        });
    }
}

pub mod cli;

#[cfg(test)]
mod tests {
    use super::*;

    fn tls_files(dir: &std::path::Path) -> (PathBuf, PathBuf) {
        let cert = dir.join("cert.pem");
        let key = dir.join("key.pem");
        std::fs::write(&cert, "cert").unwrap();
        std::fs::write(&key, "key").unwrap();
        (cert, key)
    }

    #[test]
    fn loopback_bind_with_tls_files_keeps_main_listener_http() {
        let dir = tempfile::tempdir().unwrap();
        let (cert, key) = tls_files(dir.path());
        let resolved = resolve_options(HostOptions {
            port: Some(0),
            bind: Some("127.0.0.1".into()),
            tls_cert: Some(cert.clone()),
            tls_key: Some(key.clone()),
            ..Default::default()
        })
        .unwrap();
        assert!(resolved.bind.ip().is_loopback());
        assert!(!resolved.main_tls);
        assert!(!resolved.lan_enabled);
        assert!(!resolved.lan_managed_by_cli);
        assert_eq!(resolved.tls_cert, Some(cert));
        assert_eq!(resolved.tls_key, Some(key));
    }

    #[test]
    fn cli_lan_with_tls_keeps_loopback_main_and_manages_lan_side_port() {
        let dir = tempfile::tempdir().unwrap();
        let (cert, key) = tls_files(dir.path());
        let resolved = resolve_options(HostOptions {
            port: Some(0),
            lan: true,
            tls_cert: Some(cert),
            tls_key: Some(key),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(resolved.bind.ip(), IpAddr::from([127, 0, 0, 1]));
        assert!(!resolved.main_tls);
        assert!(resolved.lan_enabled);
        assert!(resolved.lan_managed_by_cli);
    }

    #[test]
    fn cli_lan_without_tls_fails_with_lan_requires_tls() {
        // Explicit options avoid ambient TLS env; no files are supplied.
        let error = resolve_options(HostOptions {
            port: Some(0),
            bind: Some("127.0.0.1".into()),
            lan: true,
            ..Default::default()
        })
        .err()
        .unwrap();
        assert!(error.starts_with("lan_requires_tls"), "{error}");
    }

    #[test]
    fn non_loopback_bind_keeps_single_port_main_https() {
        let dir = tempfile::tempdir().unwrap();
        let (cert, key) = tls_files(dir.path());
        let resolved = resolve_options(HostOptions {
            port: Some(0),
            bind: Some("0.0.0.0".into()),
            tls_cert: Some(cert),
            tls_key: Some(key),
            ..Default::default()
        })
        .unwrap();
        assert!(resolved.main_tls);
        assert!(resolved.lan_enabled);
        assert!(resolved.lan_managed_by_cli);
        assert!(resolved.bind.ip().is_unspecified());
    }
}
