//! Self-hosted Xgrass control plane: accounts, enrollment, node sync, key
//! claim/retrieval and static SPA hosting. It never runs a ChatService.

pub mod admin;
pub mod api;
pub mod auth;
pub mod policy;
pub mod push;
pub mod relay;
pub mod store;

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::auth::ServerState;
use crate::relay::RelayConfig;
use crate::store::ServerStore;

#[derive(Clone, Default)]
pub struct ServerOptions {
    pub port: Option<u16>,
    pub bind: Option<IpAddr>,
    pub data_dir: Option<PathBuf>,
    pub ui_dir: Option<PathBuf>,
    pub admin_dir: Option<PathBuf>,
    pub admin_hosts: Option<Vec<String>>,
    pub tls_cert: Option<PathBuf>,
    pub tls_key: Option<PathBuf>,
    pub relay: Option<RelayConfig>,
    /// Optional push transport override for isolated tests.
    pub push_sender: Option<Arc<dyn crate::push::PushSender>>,
}

impl std::fmt::Debug for ServerOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerOptions")
            .field("port", &self.port)
            .field("bind", &self.bind)
            .field("data_dir", &self.data_dir)
            .field("ui_dir", &self.ui_dir)
            .field("admin_dir", &self.admin_dir)
            .field("admin_hosts", &self.admin_hosts)
            .field("tls_cert", &self.tls_cert)
            .field("tls_key", &self.tls_key)
            .field("relay", &self.relay)
            .field("push_sender_configured", &self.push_sender.is_some())
            .finish()
    }
}

pub fn default_data_dir() -> Result<PathBuf, String> {
    if let Ok(value) = std::env::var("XGRASS_SERVER_DATA_DIR") {
        if !value.trim().is_empty() {
            return Ok(PathBuf::from(value.trim()));
        }
    }
    if let Ok(value) = std::env::var("XGRASS_HOME") {
        if !value.trim().is_empty() {
            return Ok(PathBuf::from(value.trim()).join("server"));
        }
    }
    dirs::home_dir()
        .map(|home| home.join(".xgrass-chat").join("server"))
        .ok_or_else(|| "cannot determine home directory; set XGRASS_SERVER_DATA_DIR".to_string())
}

pub fn default_ui_dir() -> Option<PathBuf> {
    if let Ok(value) = std::env::var("XGRASS_UI_DIR") {
        if !value.trim().is_empty() {
            let path = PathBuf::from(value.trim());
            if path.is_dir() {
                return Some(path);
            }
        }
    }
    let local = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../ui/dist");
    if local.is_dir() {
        return Some(local);
    }
    let cwd = std::env::current_dir().ok()?.join("ui/dist");
    if cwd.is_dir() {
        Some(cwd)
    } else {
        None
    }
}

pub fn default_admin_dir() -> Option<PathBuf> {
    if let Ok(value) = std::env::var("XGRASS_ADMIN_DIR") {
        if !value.trim().is_empty() {
            let path = PathBuf::from(value.trim());
            if path.is_dir() {
                return Some(path);
            }
        }
    }
    let local = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../admin/dist");
    if local.is_dir() {
        return Some(local);
    }
    let cwd = std::env::current_dir().ok()?.join("admin/dist");
    if cwd.is_dir() {
        Some(cwd)
    } else {
        None
    }
}

pub fn resolve_port(cli_port: Option<u16>) -> Result<u16, String> {
    if let Some(port) = cli_port {
        return Ok(port);
    }
    if let Ok(value) = std::env::var("XGRASS_SERVER_PORT") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return trimmed
                .parse::<u16>()
                .map_err(|_| format!("invalid XGRASS_SERVER_PORT: {trimmed}"));
        }
    }
    Ok(3100)
}

pub fn resolve_bind_value(
    cli_bind: Option<IpAddr>,
    env_value: Option<&str>,
) -> Result<IpAddr, String> {
    if let Some(bind) = cli_bind {
        return Ok(bind);
    }
    if let Some(value) = env_value {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return trimmed
                .parse::<IpAddr>()
                .map_err(|_| format!("invalid XGRASS_SERVER_BIND: {trimmed}"));
        }
    }
    Ok(IpAddr::from([127, 0, 0, 1]))
}

pub fn resolve_bind(cli_bind: Option<IpAddr>) -> Result<IpAddr, String> {
    let env_value = std::env::var("XGRASS_SERVER_BIND").ok();
    resolve_bind_value(cli_bind, env_value.as_deref())
}

pub struct RunningServer {
    pub state: ServerState,
    pub port: u16,
    pub ingress_port: Option<u16>,
    pub tls: bool,
    pub shutdown: CancellationToken,
    serve_task: tokio::task::JoinHandle<()>,
    ingress_task: Option<tokio::task::JoinHandle<()>>,
}

impl RunningServer {
    pub async fn stop(self) {
        self.shutdown.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(5), self.serve_task).await;
        if let Some(task) = self.ingress_task {
            let _ = tokio::time::timeout(Duration::from_secs(3), task).await;
        }
    }
}

pub async fn start_server(options: ServerOptions) -> Result<RunningServer, String> {
    let data_dir = match options.data_dir.clone() {
        Some(dir) => dir,
        None => default_data_dir()?,
    };
    let store = Arc::new(ServerStore::open(&data_dir).await?);
    start_server_with_store(options, store).await
}

pub async fn start_server_with_store(
    options: ServerOptions,
    store: Arc<ServerStore>,
) -> Result<RunningServer, String> {
    let port = resolve_port(options.port)?;
    let bind_ip = resolve_bind(options.bind)?;
    let addr = SocketAddr::new(bind_ip, port);
    let relay_config = options.relay.clone().unwrap_or_else(RelayConfig::from_env);
    relay_config
        .validate()
        .map_err(|error| format!("invalid relay configuration: {error}"))?;
    let ui_dir = options.ui_dir.clone().or_else(default_ui_dir);
    let mut state = ServerState::with_relay(store, ui_dir, relay_config);
    relay::store::hydrate_runtime_policy(&state).await?;
    if let Some(push_sender) = options.push_sender.clone() {
        state.push = push_sender;
    }
    if let Some(admin_dir) = options.admin_dir.clone() {
        state.admin_dir = Some(admin_dir);
    }
    if let Some(admin_hosts) = options.admin_hosts.clone() {
        state.admin_hosts = Arc::new(admin_hosts);
    }

    let tls_cert = options.tls_cert.clone().or_else(|| {
        std::env::var("XGRASS_SERVER_TLS_CERT")
            .ok()
            .map(PathBuf::from)
    });
    let tls_key = options.tls_key.clone().or_else(|| {
        std::env::var("XGRASS_SERVER_TLS_KEY")
            .ok()
            .map(PathBuf::from)
    });
    if tls_cert.is_some() != tls_key.is_some() {
        return Err(
            "XGRASS_SERVER_TLS_CERT and XGRASS_SERVER_TLS_KEY must be provided together".into(),
        );
    }
    let tls = tls_cert.is_some();

    let listener = std::net::TcpListener::bind(addr)
        .map_err(|error| format!("cannot bind {addr}: {error}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|error| format!("configure listener: {error}"))?;
    let local_addr = listener
        .local_addr()
        .map_err(|error| format!("listener address: {error}"))?;
    let port = local_addr.port();

    let router = api::build_router(state.clone());
    let shutdown = CancellationToken::new();

    // Private business ingress (Caddy -> 127.0.0.1:3101 by default). Always
    // bound so admin can enable relay without restarting; per-request auth
    // still consults the live master switch.
    let (ingress_task, ingress_port) = {
        let bind = state.relay.config.ingress_bind;
        let listener = tokio::net::TcpListener::bind(bind)
            .await
            .map_err(|error| format!("cannot bind relay ingress {bind}: {error}"))?;
        let local = listener
            .local_addr()
            .map_err(|error| format!("relay ingress address: {error}"))?;
        let ingress_router = relay::ingress::build_ingress_router(state.clone());
        let ingress_shutdown = shutdown.clone();
        let task = tokio::spawn(async move {
            let result = axum::serve(
                listener,
                ingress_router.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async move {
                ingress_shutdown.cancelled().await;
            })
            .await;
            if let Err(error) = result {
                tracing::warn!("relay ingress stopped: {error}");
            }
        });
        (Some(task), Some(local.port()))
    };
    let handle = axum_server::Handle::new();
    let shutdown_handle = handle.clone();
    let token_for_task = shutdown.clone();

    let serve_task = if let (Some(cert), Some(key)) = (tls_cert, tls_key) {
        // Workspace features enable both rustls providers (axum-server pulls in
        // aws-lc-rs, reqwest pulls in ring); install one explicitly so TLS
        // listeners do not panic on the process-level provider lookup.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let tls_config = axum_server::tls_rustls::RustlsConfig::from_pem_file(&cert, &key)
            .await
            .map_err(|error| format!("load server TLS certificate/key: {error}"))?;
        let server = axum_server::from_tcp_rustls(listener, tls_config).handle(handle);
        tokio::spawn(async move {
            tokio::spawn(async move {
                token_for_task.cancelled().await;
                shutdown_handle.graceful_shutdown(Some(Duration::from_secs(3)));
            });
            if let Err(error) = server.serve(router.into_make_service()).await {
                tracing::warn!("xgrass-server stopped: {error}");
            }
        })
    } else {
        let server = axum_server::from_tcp(listener).handle(handle);
        tokio::spawn(async move {
            tokio::spawn(async move {
                token_for_task.cancelled().await;
                shutdown_handle.graceful_shutdown(Some(Duration::from_secs(3)));
            });
            if let Err(error) = server.serve(router.into_make_service()).await {
                tracing::warn!("xgrass-server stopped: {error}");
            }
        })
    };

    let scheme = if tls { "https" } else { "http" };
    tracing::info!("xgrass-server listening on {scheme}://{local_addr}");

    relay::spawn_maintenance(state.clone(), shutdown.clone());
    relay::usage::spawn_flush_loop(
        state.relay.usage.clone(),
        state.store.clone(),
        Duration::from_secs(state.relay.config.usage_flush_secs.max(1)),
        shutdown.clone(),
    );
    Ok(RunningServer {
        state,
        port,
        ingress_port,
        tls,
        shutdown,
        serve_task,
        ingress_task,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_bind_prefers_cli_then_valid_env_then_default() {
        assert_eq!(
            resolve_bind_value(None, None).unwrap(),
            IpAddr::from([127, 0, 0, 1])
        );
        assert_eq!(
            resolve_bind_value(None, Some("   ")).unwrap(),
            IpAddr::from([127, 0, 0, 1])
        );
        assert_eq!(
            resolve_bind_value(None, Some(" 0.0.0.0 ")).unwrap(),
            IpAddr::from([0, 0, 0, 0])
        );
        assert_eq!(
            resolve_bind_value(None, Some("::1")).unwrap(),
            "::1".parse::<IpAddr>().unwrap()
        );
        let invalid = resolve_bind_value(None, Some("not-an-ip")).unwrap_err();
        assert!(invalid.contains("XGRASS_SERVER_BIND"), "{invalid}");
        let explicit = IpAddr::from([192, 0, 2, 10]);
        assert_eq!(
            resolve_bind_value(Some(explicit), Some("not-an-ip")).unwrap(),
            explicit
        );
        assert_eq!(
            resolve_bind_value(Some(explicit), Some("0.0.0.0")).unwrap(),
            explicit
        );
    }
}
