//! Optional outbound sync from a node to a self-hosted Server.
//!
//! Nothing leaves the machine unless `XGRASS_SERVER_URL` is explicitly set AND
//! this node was enrolled with a one-time code (stored device credential).
//! Server offline never blocks local startup or CRUD.

use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use crate::keys::HarnessStore;
use crate::state::HostState;

const FULL_SYNC_INTERVAL: Duration = Duration::from_secs(5 * 60);
const ENROLL_TIMEOUT: Duration = Duration::from_secs(20);
const SYNC_TIMEOUT: Duration = Duration::from_secs(30);

pub fn normalize_server_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("server URL is required".into());
    }
    let parsed =
        url::Url::parse(trimmed).map_err(|error| format!("invalid server URL: {error}"))?;
    if !matches!(parsed.scheme(), "https" | "http") {
        return Err(
            "server URL must use https (http is only allowed for loopback development)".into(),
        );
    }
    let host = parsed.host_str().unwrap_or("");
    let loopback = matches!(host, "127.0.0.1" | "localhost" | "::1" | "[::1]");
    if parsed.scheme() == "http" && !loopback {
        return Err("remote server URLs must use https".into());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("server URL must not contain a query or fragment".into());
    }
    Ok(trimmed.to_string())
}

fn configured_server_url() -> Result<Option<String>, String> {
    let Ok(value) = std::env::var("XGRASS_SERVER_URL") else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    normalize_server_url(trimmed).map(Some)
}

fn http_client(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| error.to_string())
}

#[derive(Debug, Deserialize)]
struct EnrollResponse {
    harness_id: String,
    device_credential: String,
}

#[derive(Debug, Deserialize)]
struct SyncResponse {
    accepted_revision: i64,
    #[serde(default)]
    frp: Option<crate::frpc::FrpConfig>,
}

pub async fn enroll_with_store(
    store: &HarnessStore,
    server_url: &str,
    enroll_code: &str,
    name: Option<String>,
) -> Result<serde_json::Value, String> {
    let server_url = normalize_server_url(server_url)?;
    let code = enroll_code.trim();
    if code.is_empty() {
        return Err("enrollment code is required".into());
    }
    let harness_id = store.harness_id()?;
    let harness_name = name
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "Xgrass Node".to_string());
    let client = http_client(ENROLL_TIMEOUT)?;
    let url = format!("{server_url}/v1/harness/enroll");
    let response = client
        .post(&url)
        .json(&json!({
            "harness_id": harness_id,
            "name": harness_name,
            "enroll_code": code,
        }))
        .send()
        .await
        .map_err(|error| format!("cannot reach server: {error}"))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        let message = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|value| {
                value
                    .get("message")
                    .or_else(|| value.get("error"))
                    .and_then(|item| item.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| format!("server returned HTTP {}", status.as_u16()));
        return Err(format!("enrollment rejected: {message}"));
    }
    let parsed: EnrollResponse = serde_json::from_str(&text)
        .map_err(|error| format!("invalid enrollment response: {error}"))?;
    if parsed.harness_id != harness_id {
        return Err("enrollment response harness_id does not match this node".into());
    }
    if parsed.device_credential.trim().is_empty() {
        return Err("enrollment response missing device credential".into());
    }
    store.save_enrollment(&server_url, parsed.device_credential.trim(), &harness_name)?;
    Ok(json!({
        "harness_id": harness_id,
        "harness_name": harness_name,
        "server_url": server_url,
        "enrolled": true,
    }))
}

pub async fn enroll_node(
    state: &HostState,
    server_url: &str,
    enroll_code: &str,
    name: Option<String>,
) -> Result<serde_json::Value, String> {
    enroll_with_store(&state.store, server_url, enroll_code, name).await
}

/// Spawn the background sync task. It never blocks local CRUD.
pub fn spawn_sync_loop(state: HostState) {
    tokio::spawn(async move {
        let mut attempt: u32 = 0;
        loop {
            match sync_once(&state).await {
                Ok(Outcome::Synced) => {
                    attempt = 0;
                    let jitter = rand::random::<u64>() % 60_000;
                    let sleep =
                        tokio::time::sleep(FULL_SYNC_INTERVAL + Duration::from_millis(jitter));
                    tokio::pin!(sleep);
                    tokio::select! {
                        _ = sleep => {}
                        _ = state.sync_notify.notified() => {}
                        _ = state.shutdown.cancelled() => break,
                    }
                }
                Ok(Outcome::Idle) => {
                    // Not configured/enrolled: wait for enrollment/config
                    // changes without hammering anything.
                    tokio::select! {
                        _ = state.sync_notify.notified() => {}
                        _ = tokio::time::sleep(Duration::from_secs(60)) => {}
                        _ = state.shutdown.cancelled() => break,
                    }
                }
                Err(error) => {
                    tracing::warn!("server sync failed: {error}");
                    let _ = state.store.set_sync_result(None, Some(&error));
                    attempt = attempt.saturating_add(1);
                    let base = 2u64.saturating_pow(attempt.min(6)).min(60);
                    let jitter = rand::random::<u64>() % 1000;
                    let sleep = tokio::time::sleep(
                        Duration::from_secs(base) + Duration::from_millis(jitter),
                    );
                    tokio::pin!(sleep);
                    tokio::select! {
                        _ = sleep => {}
                        _ = state.sync_notify.notified() => {}
                        _ = state.shutdown.cancelled() => break,
                    }
                }
            }
        }
    });
}

enum Outcome {
    Synced,
    Idle,
}

async fn sync_once(state: &HostState) -> Result<Outcome, String> {
    let Some(env_url) = configured_server_url()? else {
        return Ok(Outcome::Idle);
    };
    let config = state.store.sync_config()?;
    let Some(stored_url) = config.server_url.as_deref() else {
        return Ok(Outcome::Idle);
    };
    if normalize_server_url(stored_url)? != env_url {
        return Err(
            "XGRASS_SERVER_URL does not match this node's enrolled server; re-enroll locally"
                .into(),
        );
    }
    let Some(device_credential) = config.device_credential.as_deref() else {
        return Ok(Outcome::Idle);
    };
    let (revision, keys) = state.store.sync_snapshot()?;
    let harness_id = state.store.harness_id()?;
    let name = config
        .harness_name
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "Xgrass Node".to_string());
    let client = http_client(SYNC_TIMEOUT)?;
    let response = client
        .post(format!("{env_url}/v1/harness/sync"))
        .bearer_auth(device_credential)
        .json(&json!({
            "harness_id": harness_id,
            "name": name,
            "revision": revision,
            "keys": keys,
        }))
        .send()
        .await
        .map_err(|error| format!("sync request failed: {error}"))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        let message = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|value| {
                value
                    .get("message")
                    .or_else(|| value.get("error"))
                    .and_then(|item| item.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
        return Err(format!("sync rejected ({status}): {message}"));
    }
    let parsed: SyncResponse =
        serde_json::from_str(&text).map_err(|error| format!("invalid sync response: {error}"))?;
    if parsed.accepted_revision < revision {
        return Err(format!(
            "server accepted a lower revision {} than local {}; re-enroll may be required",
            parsed.accepted_revision, revision
        ));
    }
    state
        .store
        .set_sync_result(Some(parsed.accepted_revision), None)?;
    state.frpc.apply(parsed.frp).await;
    Ok(Outcome::Synced)
}
