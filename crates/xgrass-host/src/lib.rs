//! Xgrass Harness host: the single process that owns a data directory's
//! `ChatService`, exposes the authenticated HTTP/SSE data plane and manages
//! node API keys.

pub mod apps_proxy;
pub mod auth;
pub mod discovery;
pub mod frpc;
pub mod keys;
pub mod notify;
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
use crate::frpc::FrpcManager;
use crate::keys::{DataDirLock, HarnessStore};
use crate::state::{allowed_origins_from_env, HostState, PROTOCOL_VERSION};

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
}

#[derive(Debug, Clone)]
pub struct ResolvedOptions {
    pub config: Config,
    pub port: u16,
    pub bind: SocketAddr,
    pub lan_enabled: bool,
    pub tls_cert: Option<PathBuf>,
    pub tls_key: Option<PathBuf>,
    pub ui_dir: Option<PathBuf>,
    pub ensure_key: bool,
    pub pipe_shutdown: bool,
    pub manage_token: Option<String>,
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
        None if options.lan => SocketAddr::new(IpAddr::from([0, 0, 0, 0]), port),
        None => SocketAddr::new(IpAddr::from([127, 0, 0, 1]), port),
    };
    let loopback = match bind.ip() {
        IpAddr::V4(ip) => ip.is_loopback(),
        IpAddr::V6(ip) => ip.is_loopback(),
    };
    let lan_enabled = options.lan || !loopback;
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
        tls_cert,
        tls_key,
        ui_dir: options.ui_dir,
        ensure_key: options.ensure_key,
        pipe_shutdown: options.pipe_shutdown || options.ensure_key,
        manage_token,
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
    tunnel_serve_task: tokio::task::JoinHandle<()>,
    lock: Arc<DataDirLock>,
    mdns: Mutex<Option<discovery::MdnsPublisher>>,
}

impl RunningHost {
    /// Trigger graceful shutdown, wait for the listener, close capabilities and
    /// release the data-directory lock. Idempotent.
    pub async fn shutdown(self) {
        self.state.request_shutdown();
        self.state.cancels.cancel_all();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(5), self.serve_task).await;
        let _ =
            tokio::time::timeout(std::time::Duration::from_secs(5), self.tunnel_serve_task).await;
        self.state.frpc.stop().await;
        self.state.set_frp_probe_challenge(None);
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
    let resolved = resolve_options(options)?;
    let data_dir = resolved.config.data_dir.clone();
    let lock = Arc::new(DataDirLock::acquire(&data_dir)?);
    let store = Arc::new(HarnessStore::open(&data_dir)?);
    let harness_id = store.harness_id()?;

    let mut startup_frp = None;
    match sync::configured_login_env()? {
        sync::LoginEnv::Absent => {}
        sync::LoginEnv::Incomplete(message) => return Err(message),
        sync::LoginEnv::Ready {
            url,
            email,
            password,
        } => {
            let (_, frp) =
                sync::login_with_store_inner(store.as_ref(), &url, &email, &password, None).await?;
            startup_frp = frp;
        }
    }

    let (bootstrap_token, ensure_token) = if resolved.ensure_key {
        match store.token_for_ensure_key()? {
            Some(token) => (None, Some((token, "api".to_string()))),
            None => {
                let token = keys::random_token("xgb_");
                (Some(token.clone()), Some((token, "bootstrap".to_string())))
            }
        }
    } else {
        (None, None)
    };

    let service = ChatService::new(resolved.config).await?;
    service.start();
    let service = Arc::new(service);

    let (revoked_tx, _) = broadcast::channel::<String>(64);
    let apps = Arc::new(AppSessions::new());
    let frpc = Arc::new(FrpcManager::new());
    let state = HostState {
        service,
        store,
        harness_id: harness_id.clone(),
        bootstrap_token,
        manage_token: resolved.manage_token.clone(),
        allowed_origins: Arc::new(allowed_origins_from_env()),
        own_origins: Arc::new(Mutex::new(Vec::new())),
        cancels: Arc::new(state::CancelRegistry::default()),
        revoked_tx,
        sync_notify: Arc::new(Notify::new()),
        shutdown: CancellationToken::new(),
        data_dir: data_dir.clone(),
        port: Arc::new(Mutex::new(None)),
        tunnel_port: Arc::new(Mutex::new(None)),
        frp_probe_challenge: Arc::new(Mutex::new(None)),
        frp_public_origin: Arc::new(Mutex::new(None)),
        frp_web_origin: state::frp_web_origin_from_env(),
        tls: resolved.tls_cert.is_some(),
        lan_enabled: resolved.lan_enabled,
        apps,
        frpc: frpc.clone(),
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

    // Dedicated loopback-only HTTP listener for the FRP tunnel. It reuses the
    // authenticated business router but never node management or bootstrap.
    let tunnel_listener = std::net::TcpListener::bind((IpAddr::from([127, 0, 0, 1]), 0))
        .map_err(|error| format!("cannot bind dedicated FRP tunnel listener: {error}"))?;
    tunnel_listener
        .set_nonblocking(true)
        .map_err(|error| format!("configure tunnel listener: {error}"))?;
    let tunnel_addr = tunnel_listener
        .local_addr()
        .map_err(|error| format!("tunnel listener address: {error}"))?;
    if let Ok(mut slot) = state.tunnel_port.lock() {
        *slot = Some(tunnel_addr.port());
    }
    tracing::info!(
        "xgrass-harness dedicated FRP tunnel listener on http://127.0.0.1:{}",
        tunnel_addr.port()
    );

    frpc.attach_state(state.clone());
    if state.frp_authorized() {
        frpc.apply(startup_frp).await;
    } else {
        frpc.apply(None).await;
    }

    let router = router::build_router(state.clone(), resolved.ui_dir.clone());
    let tunnel_router = router::build_tunnel_router(state.clone());
    let shutdown_token = state.shutdown.clone();

    let tls_config = if let (Some(cert), Some(key)) = (&resolved.tls_cert, &resolved.tls_key) {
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
    };

    let tunnel_handle = axum_server::Handle::new();
    let tunnel_shutdown_handle = tunnel_handle.clone();
    let tunnel_shutdown_token = state.shutdown.clone();
    let tunnel_server = axum_server::from_tcp(tunnel_listener).handle(tunnel_handle);
    let tunnel_serve_task = tokio::spawn(async move {
        tokio::spawn(async move {
            tunnel_shutdown_token.cancelled().await;
            tunnel_shutdown_handle.graceful_shutdown(Some(std::time::Duration::from_secs(3)));
        });
        if let Err(error) = tunnel_server.serve(tunnel_router.into_make_service()).await {
            tracing::warn!("harness FRP tunnel listener stopped: {error}");
        }
    });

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
    notify::spawn_notify_loop(state.clone());

    let mdns_publisher = if resolved.lan_enabled && state.tls {
        let name = state
            .store
            .sync_config()
            .ok()
            .and_then(|config| config.harness_name)
            .unwrap_or_else(|| "Xgrass Node".to_string());
        let advertise_ip = if local_addr.ip().is_unspecified() {
            IpAddr::from([127, 0, 0, 1])
        } else {
            local_addr.ip()
        };
        match discovery::publish(&harness_id, &name, port, advertise_ip) {
            Ok(publisher) => Some(publisher),
            Err(error) => {
                tracing::warn!("mDNS publication skipped: {error}");
                None
            }
        }
    } else if resolved.lan_enabled {
        tracing::warn!("LAN binding without TLS is not published");
        None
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

    tracing::info!(
        "xgrass-harness {} listening on {scheme}://{}:{} (protocol {PROTOCOL_VERSION})",
        harness_id,
        local_addr.ip(),
        port
    );

    Ok(RunningHost {
        state,
        port,
        tls: resolved.tls_cert.is_some(),
        ready,
        serve_task,
        tunnel_serve_task,
        lock,
        mdns: Mutex::new(mdns_publisher),
    })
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
