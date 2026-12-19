//! LAN discovery (mDNS) and certificate verification for the Tauri shell.
//!
//! Discovery is only a candidate hint. TXT carries `id/name/ver`; a candidate
//! is never sent a node key until TLS certificate + hostname verification has
//! succeeded.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::Serialize;

pub const SERVICE_TYPE: &str = "_xgrass-harness._tcp.local.";

#[derive(Debug, Clone, Serialize)]
pub struct LanCandidate {
    pub id: String,
    pub name: String,
    pub version: String,
    pub origin: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LanVerifyResult {
    pub ok: bool,
    pub kind: String,
    pub message: String,
}

fn discover_blocking(timeout: Duration) -> Result<Vec<LanCandidate>, String> {
    let daemon = mdns_sd::ServiceDaemon::new().map_err(|error| format!("start mDNS: {error}"))?;
    let receiver = daemon
        .browse(SERVICE_TYPE)
        .map_err(|error| format!("browse mDNS: {error}"))?;
    let deadline = Instant::now() + timeout;
    let mut found: HashMap<String, LanCandidate> = HashMap::new();
    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        match receiver.recv_timeout(deadline - now) {
            Ok(mdns_sd::ServiceEvent::ServiceResolved(info)) => {
                let properties = info.get_properties();
                let id = properties
                    .get_property_val_str("id")
                    .unwrap_or("")
                    .to_string();
                if id.is_empty() {
                    continue;
                }
                let name = properties
                    .get_property_val_str("name")
                    .unwrap_or("Xgrass Node")
                    .to_string();
                let version = properties
                    .get_property_val_str("ver")
                    .unwrap_or("")
                    .to_string();
                let port = info.get_port();
                if port == 0 {
                    continue;
                }
                let hostname = info.get_hostname().trim_end_matches('.').to_string();
                if hostname.is_empty() {
                    continue;
                }
                let origin = format!("https://{hostname}:{port}");
                found.entry(origin.clone()).or_insert(LanCandidate {
                    id,
                    name,
                    version,
                    origin,
                });
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let _ = daemon.stop_browse(SERVICE_TYPE);
    let _ = daemon.shutdown();
    Ok(found.into_values().collect())
}

#[tauri::command]
pub async fn lan_discover() -> Result<Vec<LanCandidate>, String> {
    tauri::async_runtime::spawn_blocking(|| discover_blocking(Duration::from_millis(1200)))
        .await
        .map_err(|error| error.to_string())?
}

fn certificate_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("certificate")
        || lower.contains("unknown issuer")
        || lower.contains("invalid peer")
        || lower.contains("bad signature")
        || lower.contains("not valid for name")
        || lower.contains("cert")
}

/// Verify TLS certificate + hostname for a LAN candidate WITHOUT sending any
/// node credential. Returns a structured error kind so callers surface cert
/// problems explicitly instead of silently falling back.
#[tauri::command]
pub async fn lan_verify(origin: String) -> LanVerifyResult {
    let trimmed = origin.trim().trim_end_matches('/');
    let parsed = match url::Url::parse(trimmed) {
        Ok(parsed) if parsed.scheme() == "https" => parsed,
        Ok(_) => {
            return LanVerifyResult {
                ok: false,
                kind: "insecure".into(),
                message: "LAN 节点必须使用 HTTPS".into(),
            }
        }
        Err(error) => {
            return LanVerifyResult {
                ok: false,
                kind: "invalid".into(),
                message: format!("节点地址无效: {error}"),
            }
        }
    };
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(1800))
        .connect_timeout(Duration::from_millis(1200))
        .redirect(reqwest::redirect::Policy::none());
    if let Ok(path) = std::env::var("XGRASS_TRUSTED_CA") {
        let trimmed_path = path.trim();
        if !trimmed_path.is_empty() {
            if let Ok(bytes) = std::fs::read(trimmed_path) {
                if let Ok(cert) = reqwest::Certificate::from_pem(&bytes) {
                    builder = builder.add_root_certificate(cert);
                }
            }
        }
    }
    let client = match builder.build() {
        Ok(client) => client,
        Err(error) => {
            return LanVerifyResult {
                ok: false,
                kind: "internal".into(),
                message: error.to_string(),
            }
        }
    };
    match client.get(parsed).send().await {
        Ok(_response) => LanVerifyResult {
            ok: true,
            kind: "ok".into(),
            message: String::new(),
        },
        Err(error) => {
            let message = error.to_string();
            let kind = if certificate_error(&message) {
                "certificate"
            } else {
                "unreachable"
            };
            LanVerifyResult {
                ok: false,
                kind: kind.into(),
                message,
            }
        }
    }
}
