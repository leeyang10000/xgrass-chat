//! Embedded Android node bridge (`libxgrass_android.so`).
//!
//! Reuses the real `xgrass-host` data plane (never a mock server) and exposes
//! a narrow JNI surface to `com.xgrass.chat.node`. Desktop tests exercise the
//! same host/bridge logic without JNI.

use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

pub const BRIDGE_ABI_VERSION: u32 = 1;

#[cfg(target_os = "android")]
mod jni_bridge;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartConfig {
    pub root_dir: String,
    #[serde(default)]
    pub manage_token: String,
    #[serde(default)]
    pub lan_addresses: Vec<String>,
    #[serde(default)]
    pub relay_web_origin: Option<String>,
    #[serde(default)]
    pub relay_node_suffix: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadyProjection {
    pub protocol_version: u32,
    pub host_epoch: String,
    pub harness_id: String,
    pub origin: String,
    pub trusted_cert_pem: String,
    pub business_token: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeError {
    pub ok: bool,
    pub error: String,
}

impl From<String> for BridgeError {
    fn from(error: String) -> Self {
        Self { ok: false, error }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartResponse {
    pub ok: bool,
    #[serde(flatten)]
    pub ready: ReadyProjection,
}

pub fn usable_lan_ip(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !v4.is_loopback()
                && !v4.is_unspecified()
                && !v4.is_link_local()
                && !v4.is_multicast()
                && !v4.is_broadcast()
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            !v6.is_loopback()
                && !v6.is_unspecified()
                && !v6.is_multicast()
                && (first & 0xffc0) != 0xfe80
        }
    }
}

pub fn parse_lan_addresses(raw: &[String]) -> Vec<IpAddr> {
    raw.iter()
        .filter_map(|value| value.trim().parse::<IpAddr>().ok())
        .filter(usable_lan_ip)
        .collect()
}

pub fn parse_address_csv(csv: &str) -> Vec<IpAddr> {
    csv.split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .filter_map(|value| value.parse::<IpAddr>().ok())
        .filter(usable_lan_ip)
        .collect()
}

pub fn host_options(config: &StartConfig) -> Result<xgrass_host::HostOptions, String> {
    if config.root_dir.trim().is_empty() {
        return Err("root_dir is required".into());
    }
    if config.manage_token.trim().is_empty() {
        return Err("manage_token is required".into());
    }
    Ok(xgrass_host::HostOptions {
        embedded: Some(xgrass_host::EmbeddedOptions {
            root_dir: PathBuf::from(config.root_dir.trim()),
            manage_token: config.manage_token.trim().to_string(),
            lan_addresses: parse_lan_addresses(&config.lan_addresses),
            relay_web_origin: config.relay_web_origin.clone(),
            relay_node_suffix: config.relay_node_suffix.clone(),
        }),
        ..Default::default()
    })
}

pub fn ready_projection(
    host_epoch: String,
    host: &xgrass_host::RunningHost,
    root_dir: &std::path::Path,
) -> Result<ReadyProjection, String> {
    let ready = host
        .ready
        .as_ref()
        .ok_or_else(|| "embedded host did not produce a business token".to_string())?;
    let cert_path = root_dir
        .join(xgrass_host::lan_cert::LOCAL_CERT_DIR)
        .join(xgrass_host::lan_cert::LAN_CERT_FILE);
    let trusted_cert_pem = std::fs::read_to_string(&cert_path).map_err(|error| {
        format!(
            "read local TLS certificate {}: {error}",
            cert_path.display()
        )
    })?;
    Ok(ReadyProjection {
        protocol_version: ready.protocol_version,
        host_epoch,
        harness_id: ready.harness_id.clone(),
        origin: host.origin(),
        trusted_cert_pem,
        business_token: ready.token.clone(),
    })
}

/// Serialized host lifecycle used by the JNI layer. Starts and stops are
/// serialized; `stop(epoch)` only stops a matching instance.
pub struct EmbeddedHostManager {
    runtime: tokio::runtime::Runtime,
    inner: Mutex<Option<RunningEntry>>,
}

struct RunningEntry {
    host_epoch: String,
    host: xgrass_host::RunningHost,
}

impl EmbeddedHostManager {
    pub fn new() -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .thread_name("xgrass-android")
            .build()
            .map_err(|error| format!("build embedded runtime: {error}"))?;
        Ok(Self {
            runtime,
            inner: Mutex::new(None),
        })
    }

    pub fn start(&self, config: StartConfig) -> Result<(ReadyProjection, String), String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "embedded host lock poisoned".to_string())?;
        if guard.is_some() {
            return Err("already_running: an embedded host is already active".into());
        }
        let options = host_options(&config)?;
        let root_dir = PathBuf::from(config.root_dir.trim());
        let host_epoch = format!("host_{}", uuid::Uuid::new_v4().simple());
        let host = self
            .runtime
            .block_on(xgrass_host::start_host(options))
            .map_err(|error| format!("start embedded host: {error}"))?;
        let ready = ready_projection(host_epoch.clone(), &host, &root_dir)?;
        *guard = Some(RunningEntry {
            host_epoch: host_epoch.clone(),
            host,
        });
        Ok((ready, host_epoch))
    }

    /// Idempotent stop. Returns true when the matching instance was stopped.
    pub fn stop(&self, host_epoch: &str) -> bool {
        let taken = {
            let Ok(mut guard) = self.inner.lock() else {
                return false;
            };
            match guard.as_ref() {
                Some(entry) if entry.host_epoch == host_epoch => guard.take(),
                _ => None,
            }
        };
        let Some(entry) = taken else {
            return false;
        };
        self.runtime.block_on(entry.host.shutdown());
        true
    }

    pub fn stop_any(&self) {
        let taken = self.inner.lock().ok().and_then(|mut guard| guard.take());
        if let Some(entry) = taken {
            self.runtime.block_on(entry.host.shutdown());
        }
    }

    pub fn update_lan_addresses(&self, host_epoch: &str, csv: &str) -> Result<String, String> {
        let guard = self
            .inner
            .lock()
            .map_err(|_| "embedded host lock poisoned".to_string())?;
        let Some(entry) = guard.as_ref() else {
            return Err("not_running: node is not running".into());
        };
        if entry.host_epoch != host_epoch {
            return Err("stale_host_epoch: node instance does not match".into());
        }
        let mut ips = Vec::new();
        for ip in parse_address_csv(csv) {
            if let IpAddr::V4(v4) = ip {
                if !ips.contains(&v4) {
                    ips.push(v4);
                }
            }
        }
        let view = self
            .runtime
            .block_on(
                entry
                    .host
                    .state
                    .lan
                    .refresh_addresses(&entry.host.state, ips),
            )
            .map_err(|error| format!("update LAN addresses: {error}"))?;
        serde_json::to_string(&view).map_err(|error| error.to_string())
    }

    pub fn host_epoch(&self) -> Option<String> {
        self.inner
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(|entry| entry.host_epoch.clone()))
    }

    /// Internal Live CUA commands. Media never crosses this boundary.
    pub fn live_command(&self, host_epoch: &str, command_json: &str) -> Result<String, String> {
        let value: serde_json::Value = serde_json::from_str(command_json)
            .map_err(|error| format!("invalid live command: {error}"))?;
        let op = value
            .get("op")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let live_epoch = value
            .get("liveEpoch")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        let guard = self
            .inner
            .lock()
            .map_err(|_| "embedded host lock poisoned".to_string())?;
        let Some(entry) = guard.as_ref() else {
            return Err("not_running: node is not running".into());
        };
        if entry.host_epoch != host_epoch {
            return Err("stale_host_epoch: node instance does not match".into());
        }
        let service = entry.host.state.service.clone();
        drop(guard);
        let result = match op {
            "begin" => {
                let package = value
                    .get("targetPackage")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                self.runtime
                    .block_on(service.begin_live(live_epoch, &package))
                    .map_err(|error| format!("{}:{}", error.code, error.message))
            }
            "invoke" => {
                let turn_epoch = value
                    .get("turnEpoch")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0);
                let call_id = value
                    .get("callId")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let tool = value
                    .get("tool")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let args = value.get("args").cloned().unwrap_or(serde_json::json!({}));
                self.runtime
                    .block_on(service.invoke_live(live_epoch, turn_epoch, &call_id, &tool, args))
                    .map_err(|error| format!("{}:{}", error.code, error.message))
            }
            "cancel" => {
                let reason = value
                    .get("reason")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("cancel")
                    .to_string();
                service
                    .cancel_live_turn(live_epoch, &reason)
                    .map_err(|error| format!("{}:{}", error.code, error.message))
            }
            "end" => service
                .end_live(live_epoch)
                .map_err(|error| format!("{}:{}", error.code, error.message)),
            _ => Err("unknown_live_op".into()),
        }?;
        Ok(serde_json::json!({ "ok": true, "data": result }).to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;
    use xgrass_core::mobile_control::{
        MobileActionRequest, MobileActionResponse, MobileControlBackend, MobileControlError,
        MobileControlProjection,
    };

    struct FakeBackend {
        projection: Mutex<MobileControlProjection>,
        calls: AtomicU64,
    }

    impl FakeBackend {
        fn new() -> Self {
            Self {
                projection: Mutex::new(MobileControlProjection {
                    state: "Active".into(),
                    grant_epoch: 3,
                    host_epoch: "fake".into(),
                    packages: vec!["com.example.a".into()],
                    allow_screenshot: false,
                    accessibility_bound: true,
                    remaining_ms: Some(600_000),
                    reason: None,
                    route: "main".into(),
                    surface_epoch: 0,
                    allow_local_ocr: false,
                    ..Default::default()
                }),
                calls: AtomicU64::new(0),
            }
        }
    }

    #[async_trait::async_trait]
    impl MobileControlBackend for FakeBackend {
        fn projection(&self) -> MobileControlProjection {
            self.projection.lock().unwrap().clone()
        }
        async fn request(
            &self,
            request: MobileActionRequest,
            _cancel: Option<tokio_util::sync::CancellationToken>,
        ) -> Result<MobileActionResponse, MobileControlError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(MobileActionResponse {
                result: xgrass_core::mobile_control::MobileActionResult {
                    version: 1,
                    request_id: request.request_id,
                    ok: true,
                    code: None,
                    message: None,
                    data: Some(serde_json::json!({"ok": true})),
                },
                image: None,
            })
        }
        fn release_task(&self, _host_epoch: &str, _grant_epoch: u64, _task_id: i64) {}
        fn revoke(&self) {
            self.projection.lock().unwrap().state = "Expired".into();
        }
        fn shutdown(&self) {}
    }

    fn client_for(cert_pem: &str) -> reqwest::Client {
        client_for_certs(&[cert_pem])
    }

    fn client_for_certs(cert_pems: &[&str]) -> reqwest::Client {
        let mut builder = reqwest::Client::builder();
        for pem in cert_pems {
            let cert = reqwest::Certificate::from_pem(pem.as_bytes()).unwrap();
            builder = builder.add_root_certificate(cert);
        }
        builder
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap()
    }

    #[tokio::test]
    async fn embedded_host_requires_bearer_and_reuses_identity_storage() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("node");
        let backend = Arc::new(FakeBackend::new());
        xgrass_core::mobile_control::register_mobile_backend(backend.clone());
        let manage = "manage-token-test";
        let config = StartConfig {
            root_dir: root.to_string_lossy().into_owned(),
            manage_token: manage.into(),
            lan_addresses: vec![],
            relay_web_origin: None,
            relay_node_suffix: None,
        };
        let first_epoch = "host_one".to_string();
        let host = xgrass_host::start_host(host_options(&config).unwrap())
            .await
            .unwrap();
        let ready = ready_projection(first_epoch, &host, &root).unwrap();
        assert!(ready.origin.starts_with("https://127.0.0.1:"));
        assert_eq!(ready.protocol_version, 1);
        let client = client_for(&ready.trusted_cert_pem);
        // Missing bearer is rejected even though no ordinary key was revoked.
        let unauthorized = client
            .get(format!("{}/api/meta", ready.origin))
            .send()
            .await
            .unwrap();
        assert_eq!(unauthorized.status(), 401);
        // Business key authenticates chat data and cannot manage node keys.
        let meta: serde_json::Value = client
            .get(format!("{}/api/meta", ready.origin))
            .bearer_auth(&ready.business_token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(meta["harness_id"], ready.harness_id);
        assert_eq!(meta["capabilities"]["apps"], false);
        assert_eq!(meta["capabilities"]["pty"], false);
        assert_eq!(meta["capabilities"]["models"], true);
        let forbidden = client
            .get(format!("{}/api/node/keys", ready.origin))
            .bearer_auth(&ready.business_token)
            .send()
            .await
            .unwrap();
        assert_eq!(forbidden.status(), 403);
        let keys_forbidden = client
            .post(format!("{}/api/keys", ready.origin))
            .bearer_auth(&ready.business_token)
            .json(&serde_json::json!({"name": "x"}))
            .send()
            .await
            .unwrap();
        assert_eq!(keys_forbidden.status(), 403);
        // Management credential works only on /api/node/*.
        let keys: serde_json::Value = client
            .get(format!("{}/api/node/keys", ready.origin))
            .bearer_auth(manage)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(keys["keys"].is_array());
        let managed_chat = client
            .get(format!("{}/api/meta", ready.origin))
            .bearer_auth(manage)
            .send()
            .await
            .unwrap();
        assert_eq!(managed_chat.status(), 403);
        let harness_id = ready.harness_id.clone();
        host.shutdown().await;

        // Restart keeps harness id and history database.
        let second_epoch = "host_two".to_string();
        let host = xgrass_host::start_host(host_options(&config).unwrap())
            .await
            .unwrap();
        let ready = ready_projection(second_epoch, &host, &root).unwrap();
        assert_eq!(ready.harness_id, harness_id);
        assert!(root.join("data").join("xgrass.db").is_file());
        host.shutdown().await;
        xgrass_core::mobile_control::clear_mobile_backend();
    }

    #[test]
    fn lan_address_parsing_rejects_loopback_and_unspecified() {
        let ips = parse_address_csv("192.168.1.20, 127.0.0.1,0.0.0.0, fe80::1, 10.0.0.5");
        assert_eq!(ips.len(), 2);
        assert!(ips.contains(&"192.168.1.20".parse().unwrap()));
        assert!(ips.contains(&"10.0.0.5".parse().unwrap()));
    }

    #[test]
    fn manager_start_stop_epoch_is_idempotent_and_matches() {
        let _ = tracing_subscriber::fmt().with_test_writer().try_init();
        let dir = tempfile::tempdir().unwrap();
        xgrass_core::mobile_control::register_mobile_backend(Arc::new(FakeBackend::new()));
        let manager = EmbeddedHostManager::new().unwrap();
        let config = StartConfig {
            root_dir: dir.path().join("node").to_string_lossy().into_owned(),
            manage_token: "m".into(),
            lan_addresses: vec![],
            relay_web_origin: None,
            relay_node_suffix: None,
        };
        let (ready, epoch) = manager.start(config.clone()).unwrap();
        assert!(manager.start(config.clone()).is_err());
        assert!(!manager.stop("other"));
        assert!(manager.host_epoch().as_deref() == Some(epoch.as_str()));
        assert!(manager.stop(&epoch));
        assert!(!manager.stop(&epoch));
        assert_eq!(manager.host_epoch(), None);
        let (ready_again, epoch_again) = manager
            .start(StartConfig {
                root_dir: dir.path().join("node").to_string_lossy().into_owned(),
                manage_token: "m".into(),
                ..config
            })
            .unwrap();
        assert_ne!(epoch, epoch_again);
        assert_eq!(ready.harness_id, ready_again.harness_id);
        assert!(manager.stop(&epoch_again));
        xgrass_core::mobile_control::clear_mobile_backend();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn embedded_lan_is_isolated_from_local_and_excludes_management() {
        let _ = tracing_subscriber::fmt().with_test_writer().try_init();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("node");
        let backend = Arc::new(FakeBackend::new());
        xgrass_core::mobile_control::register_mobile_backend(backend);
        let options = xgrass_host::HostOptions {
            embedded: Some(xgrass_host::EmbeddedOptions {
                root_dir: root.clone(),
                manage_token: "manage-lan".into(),
                lan_addresses: vec![IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)],
                relay_web_origin: None,
                relay_node_suffix: None,
            }),
            ..Default::default()
        };
        let host = xgrass_host::start_host(options).await.unwrap();
        let ready = ready_projection("host-lan".into(), &host, &root).unwrap();
        let client = client_for(&ready.trusted_cert_pem);

        // LAN is off by default.
        let status: serde_json::Value = client
            .get(format!("{}/api/node/lan", ready.origin))
            .bearer_auth("manage-lan")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(status["enabled"], false);

        let enabled: serde_json::Value = client
            .put(format!("{}/api/node/lan", ready.origin))
            .bearer_auth("manage-lan")
            .json(&serde_json::json!({"enabled": true}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(enabled["enabled"], true);
        assert_eq!(enabled["listening"], true);
        let lan_port = enabled["port"].as_u64().expect("LAN port") as u16;
        let fingerprint = enabled["fingerprint"].as_str().expect("fingerprint");
        assert_eq!(fingerprint.len(), 64);
        assert_eq!(enabled["addresses"], serde_json::json!(["127.0.0.1"]));
        let lan_origin = format!("https://127.0.0.1:{lan_port}");

        // Separate cert: local listener certificate is unchanged and still works.
        let local_meta = client
            .get(format!("{}/api/meta", ready.origin))
            .bearer_auth(&ready.business_token)
            .send()
            .await
            .unwrap();
        assert_eq!(local_meta.status(), 200);
        let lan_cert = std::fs::read_to_string(root.join("lan-tls").join("cert.pem")).unwrap();
        let local_cert = std::fs::read_to_string(root.join("local-tls").join("cert.pem")).unwrap();
        assert_ne!(lan_cert, local_cert);
        // A LAN client trusts the LAN certificate (independently of local TLS).
        let lan_client = client_for_certs(&[&ready.trusted_cert_pem, &lan_cert]);

        // LAN client authenticates with the business key.
        let lan_meta = lan_client
            .get(format!("{lan_origin}/api/meta"))
            .bearer_auth(&ready.business_token)
            .send()
            .await
            .unwrap();
        assert_eq!(lan_meta.status(), 200);
        // LAN never exposes node management or business key minting.
        let lan_manage = lan_client
            .get(format!("{lan_origin}/api/node/status"))
            .bearer_auth("manage-lan")
            .send()
            .await
            .unwrap();
        assert_eq!(lan_manage.status(), 404);
        let lan_keys = lan_client
            .post(format!("{lan_origin}/api/keys"))
            .bearer_auth(&ready.business_token)
            .json(&serde_json::json!({"name": "remote"}))
            .send()
            .await
            .unwrap();
        assert_eq!(lan_keys.status(), 404);
        // LAN requires a valid Bearer even though a management key was supplied.
        let lan_no_key = lan_client
            .get(format!("{lan_origin}/api/meta"))
            .send()
            .await
            .unwrap();
        assert_eq!(lan_no_key.status(), 401);

        // Network change to empty revokes the old listener but keeps local running.
        let view = host
            .state
            .lan
            .refresh_addresses(&host.state, vec![])
            .await
            .unwrap();
        assert!(!view.listening);
        let local_still = client
            .get(format!("{}/api/meta", ready.origin))
            .bearer_auth(&ready.business_token)
            .send()
            .await
            .unwrap();
        assert_eq!(local_still.status(), 200);
        host.shutdown().await;
        xgrass_core::mobile_control::clear_mobile_backend();
    }

    #[tokio::test]
    async fn revoking_last_ordinary_key_keeps_bearer_required() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("node");
        xgrass_core::mobile_control::register_mobile_backend(Arc::new(FakeBackend::new()));
        let options = xgrass_host::HostOptions {
            embedded: Some(xgrass_host::EmbeddedOptions {
                root_dir: root.clone(),
                manage_token: "manage-revoke".into(),
                lan_addresses: vec![],
                relay_web_origin: None,
                relay_node_suffix: None,
            }),
            ..Default::default()
        };
        let host = xgrass_host::start_host(options).await.unwrap();
        let ready = ready_projection("host-revoke".into(), &host, &root).unwrap();
        let client = client_for(&ready.trusted_cert_pem);
        let keys: serde_json::Value = client
            .get(format!("{}/api/node/keys", ready.origin))
            .bearer_auth("manage-revoke")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let key_id = keys["keys"]
            .as_array()
            .unwrap()
            .iter()
            .find(|key| key["name"] == "Android Local")
            .and_then(|key| key["id"].as_str())
            .unwrap()
            .to_string();
        let revoked = client
            .delete(format!("{}/api/node/keys/{key_id}", ready.origin))
            .bearer_auth("manage-revoke")
            .send()
            .await
            .unwrap();
        assert_eq!(revoked.status(), 200);
        let missing = client
            .get(format!("{}/api/meta", ready.origin))
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status(), 401);
        let old_key = client
            .get(format!("{}/api/meta", ready.origin))
            .bearer_auth(&ready.business_token)
            .send()
            .await
            .unwrap();
        assert_eq!(old_key.status(), 401);
        // A new key must be created through local management, never anonymously.
        let created: serde_json::Value = client
            .post(format!("{}/api/node/keys", ready.origin))
            .bearer_auth("manage-revoke")
            .json(&serde_json::json!({"name": "New Phone"}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let new_token = created["token"].as_str().unwrap();
        let ok = client
            .get(format!("{}/api/meta", ready.origin))
            .bearer_auth(new_token)
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status(), 200);
        host.shutdown().await;
        xgrass_core::mobile_control::clear_mobile_backend();
    }
}
