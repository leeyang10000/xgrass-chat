//! Optional outbound sync from a node to a self-hosted Server. Nothing leaves
//! the machine unless this node is enrolled with a device credential.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::json;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use xgrass_relay_protocol::PROTOCOL;

use crate::keys::HarnessStore;
use crate::relay::manager::{RelayManager, ServerRelayInfo};
use crate::state::HostState;

const FULL_SYNC_INTERVAL: Duration = Duration::from_secs(5 * 60);
const ENROLL_TIMEOUT: Duration = Duration::from_secs(20);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(30);
const SYNC_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncTrigger {
    Background,
    RelayCoordinator,
    Login,
    Enrollment,
    Direct,
}

impl SyncTrigger {
    fn as_str(self) -> &'static str {
        match self {
            Self::Background => "background",
            Self::RelayCoordinator => "relay_coordinator",
            Self::Login => "login",
            Self::Enrollment => "enrollment",
            Self::Direct => "direct",
        }
    }
}

struct SyncDiagnostic {
    trigger: SyncTrigger,
    started: Instant,
}

impl SyncDiagnostic {
    fn failure(
        &self,
        stage: &'static str,
        status: Option<u16>,
        timeout: bool,
        connect: bool,
    ) -> String {
        let duration_ms = self.started.elapsed().as_millis();
        let status_field = status
            .map(|status| format!(" status={status}"))
            .unwrap_or_default();
        let message = format!(
            "sync failed stage={} trigger={}{} timeout={} connect={} duration_ms={duration_ms}",
            stage,
            self.trigger.as_str(),
            status_field,
            timeout,
            connect
        );
        tracing::warn!(
            stage,
            trigger = self.trigger.as_str(),
            status,
            timeout,
            connect,
            duration_ms = duration_ms as u64,
            "harness sync request failed"
        );
        message
    }
}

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
    relay: Option<ServerRelayInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginEnv {
    Absent,
    Ready {
        url: String,
        email: String,
        password: String,
    },
    Incomplete(String),
}

pub fn configured_login_env() -> Result<LoginEnv, String> {
    let url_raw = std::env::var("XGRASS_SERVER_URL").unwrap_or_default();
    let email_raw = std::env::var("XGRASS_LOGIN_EMAIL").unwrap_or_default();
    let password_raw = std::env::var("XGRASS_LOGIN_PASSWORD").unwrap_or_default();

    let url_trimmed = url_raw.trim();
    let email_trimmed = email_raw.trim();
    let url_present = !url_trimmed.is_empty();
    let email_present = !email_trimmed.is_empty();
    let password_present = !password_raw.trim().is_empty();

    if !email_present && !password_present {
        return Ok(LoginEnv::Absent);
    }
    if !url_present {
        return Ok(LoginEnv::Incomplete(
            "XGRASS_LOGIN_EMAIL and XGRASS_LOGIN_PASSWORD require XGRASS_SERVER_URL".into(),
        ));
    }
    if !email_present {
        return Ok(LoginEnv::Incomplete(
            "XGRASS_SERVER_URL requires XGRASS_LOGIN_EMAIL and XGRASS_LOGIN_PASSWORD".into(),
        ));
    }
    if !password_present {
        return Ok(LoginEnv::Incomplete(
            "XGRASS_SERVER_URL requires XGRASS_LOGIN_PASSWORD".into(),
        ));
    }
    let url = normalize_server_url(url_trimmed)?;
    Ok(LoginEnv::Ready {
        url,
        email: email_trimmed.to_string(),
        password: password_raw,
    })
}

fn response_error_message(text: &str, status: reqwest::StatusCode) -> String {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|value| {
            ["message", "error", "code"].into_iter().find_map(|key| {
                value
                    .get(key)
                    .and_then(|item| item.as_str())
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(str::to_string)
            })
        })
        .unwrap_or_else(|| format!("HTTP {}", status.as_u16()))
}

fn resolve_harness_name(name: Option<String>) -> String {
    name.map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "Xgrass Node".to_string())
}

async fn harness_login_and_sync(
    client: &reqwest::Client,
    store: &HarnessStore,
    server_url: &str,
    harness_id: &str,
    harness_name: &str,
    session_token: &str,
) -> Result<(), String> {
    let response = client
        .post(format!("{server_url}/v1/harness/login"))
        .bearer_auth(session_token)
        .json(&json!({
            "harness_id": harness_id,
            "name": harness_name,
        }))
        .send()
        .await
        .map_err(|error| format!("cannot reach server: {error}"))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "harness login rejected: {}",
            response_error_message(&text, status)
        ));
    }
    let parsed: EnrollResponse = serde_json::from_str(&text)
        .map_err(|error| format!("invalid harness login response: {error}"))?;
    if parsed.harness_id != harness_id {
        return Err("harness login response harness_id does not match this node".into());
    }
    let credential = parsed.device_credential.trim();
    if credential.is_empty() || !credential.starts_with("xgd_") {
        return Err("harness login response returned an invalid device credential".into());
    }
    store.save_enrollment(server_url, credential, harness_name)?;
    sync_with_store_triggered(store, server_url, SYNC_TIMEOUT, SyncTrigger::Login)
        .await
        .map(|_| ())
}

pub async fn login_with_store(
    store: &HarnessStore,
    server_url: &str,
    email: &str,
    password: &str,
    name: Option<String>,
) -> Result<serde_json::Value, String> {
    login_with_store_inner(store, server_url, email, password, name).await
}

pub async fn login_with_store_inner(
    store: &HarnessStore,
    server_url: &str,
    email: &str,
    password: &str,
    name: Option<String>,
) -> Result<serde_json::Value, String> {
    let server_url = normalize_server_url(server_url)?;
    let email = email.trim();
    if email.is_empty() {
        return Err("login email is required".into());
    }
    if password.trim().is_empty() {
        return Err("login password is required".into());
    }
    let harness_id = store.harness_id()?;
    let config = store.sync_config()?;
    if config.device_credential.is_some() {
        let stored_url = config.server_url.as_deref().unwrap_or("");
        let stored_normalized = normalize_server_url(stored_url)?;
        if stored_normalized != server_url {
            return Err(
                "XGRASS_SERVER_URL does not match this node's enrolled server; re-enroll locally"
                    .into(),
            );
        }
        let _ =
            sync_with_store_triggered(store, &server_url, SYNC_TIMEOUT, SyncTrigger::Login).await?;
        let harness_name = config
            .harness_name
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "Xgrass Node".to_string());
        let _ = std::env::remove_var("XGRASS_LOGIN_PASSWORD");
        return Ok(json!({
            "harness_id": harness_id,
            "harness_name": harness_name,
            "server_url": server_url,
            "enrolled": true,
        }));
    }

    let harness_name = resolve_harness_name(name);
    let client = http_client(LOGIN_TIMEOUT)?;
    let response = client
        .post(format!("{server_url}/v1/auth/login"))
        .json(&json!({
            "email": email,
            "password": password,
            "client": "desktop",
        }))
        .send()
        .await
        .map_err(|error| format!("cannot reach server: {error}"))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "login rejected: {}",
            response_error_message(&text, status)
        ));
    }
    let login: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| format!("invalid login response: {error}"))?;
    let token = login
        .get("token")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "login response missing session token".to_string())?
        .to_string();

    let result = harness_login_and_sync(
        &client,
        store,
        &server_url,
        &harness_id,
        &harness_name,
        &token,
    )
    .await;

    match client
        .post(format!("{server_url}/v1/auth/logout"))
        .bearer_auth(&token)
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => {}
        Ok(response) => tracing::warn!(
            "harness login logout returned HTTP {}",
            response.status().as_u16()
        ),
        Err(error) => tracing::warn!("harness login logout failed: {error}"),
    }
    let _ = std::env::remove_var("XGRASS_LOGIN_PASSWORD");
    result?;

    Ok(json!({
        "harness_id": harness_id,
        "harness_name": harness_name,
        "server_url": server_url,
        "enrolled": true,
    }))
}

pub async fn login_with_session_token(
    store: &HarnessStore,
    server_url: &str,
    session_token: &str,
    name: Option<String>,
) -> Result<serde_json::Value, String> {
    let server_url = normalize_server_url(server_url)?;
    let session_token = session_token.trim();
    if session_token.is_empty() {
        return Err("login session token is required".into());
    }
    let harness_id = store.harness_id()?;
    let config = store.sync_config()?;
    if config.device_credential.is_some() {
        let stored_url = config.server_url.as_deref().unwrap_or("");
        let stored_normalized = normalize_server_url(stored_url)?;
        if stored_normalized != server_url {
            return Err(
                "XGRASS_SERVER_URL does not match this node's enrolled server; re-enroll locally"
                    .into(),
            );
        }
        let _ =
            sync_with_store_triggered(store, &server_url, SYNC_TIMEOUT, SyncTrigger::Login).await?;
        let harness_name = config
            .harness_name
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "Xgrass Node".to_string());
        return Ok(json!({
            "harness_id": harness_id,
            "harness_name": harness_name,
            "server_url": server_url,
            "enrolled": true,
        }));
    }
    let harness_name = resolve_harness_name(name);
    let client = http_client(LOGIN_TIMEOUT)?;
    harness_login_and_sync(
        &client,
        store,
        &server_url,
        &harness_id,
        &harness_name,
        session_token,
    )
    .await?;
    Ok(json!({
        "harness_id": harness_id,
        "harness_name": harness_name,
        "server_url": server_url,
        "enrolled": true,
    }))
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
    if let Err(error) =
        sync_with_store_triggered(store, &server_url, SYNC_TIMEOUT, SyncTrigger::Enrollment).await
    {
        tracing::warn!("initial post-enrollment sync failed (will retry): {error}");
    }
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
    let value = enroll_with_store(&state.store, server_url, enroll_code, name).await?;
    state.relay.notify();
    let _ = run_sync(state).await;
    Ok(value)
}

pub async fn login_node_with_session_token(
    state: &HostState,
    server_url: &str,
    session_token: &str,
    name: Option<String>,
) -> Result<serde_json::Value, String> {
    let value = login_with_session_token(&state.store, server_url, session_token, name).await?;
    state.relay.notify();
    let _ = run_sync(state).await;
    Ok(value)
}

enum Outcome {
    Synced,
    Idle,
}

async fn effective_server_url(store: &HarnessStore) -> Result<Option<String>, String> {
    let config = store.sync_config()?;
    let Some(stored_url) = config.server_url.as_deref() else {
        return Ok(None);
    };
    let stored = normalize_server_url(stored_url)?;
    if let Some(env_url) = configured_server_url()? {
        if env_url != stored {
            return Err(
                "XGRASS_SERVER_URL does not match this node's enrolled server; re-enroll locally required"
                    .into(),
            );
        }
    }
    Ok(Some(stored))
}

async fn run_sync_with_parts(
    store: &HarnessStore,
    relay: &RelayManager,
    timeout: Duration,
    trigger: SyncTrigger,
) -> Result<Option<ServerRelayInfo>, String> {
    let Some(stored_url) = effective_server_url(store).await? else {
        return Ok(None);
    };
    let config = store.sync_config()?;
    if config.device_credential.is_none() {
        return Ok(None);
    }
    let relay_info = sync_with_store_triggered(store, &stored_url, timeout, trigger).await?;
    relay.set_server_info(relay_info.clone());
    Ok(Some(relay_info))
}

/// Run one authenticated sync. Returns the Server relay authorization view
/// (including old Server responses, which report unsupported/disabled).
pub async fn run_sync(state: &HostState) -> Result<Option<ServerRelayInfo>, String> {
    run_sync_with_parts(
        &state.store,
        &state.relay,
        SYNC_TIMEOUT,
        SyncTrigger::Direct,
    )
    .await
}

pub(crate) async fn run_sync_triggered(
    state: &HostState,
    trigger: SyncTrigger,
) -> Result<Option<ServerRelayInfo>, String> {
    run_sync_with_parts(&state.store, &state.relay, SYNC_TIMEOUT, trigger).await
}

async fn sync_once_with_parts(
    store: &HarnessStore,
    relay: &RelayManager,
    timeout: Duration,
) -> Result<Outcome, String> {
    match run_sync_with_parts(store, relay, timeout, SyncTrigger::Background).await? {
        Some(_) => Ok(Outcome::Synced),
        None => Ok(Outcome::Idle),
    }
}

/// Spawn the background sync loop. Never blocks local chat on Server outage.
pub fn spawn_sync_loop(state: HostState) {
    let _ = spawn_sync_loop_parts(
        state.store,
        state.relay,
        state.sync_notify,
        state.shutdown,
        SYNC_TIMEOUT,
    );
}

fn spawn_sync_loop_parts(
    store: Arc<HarnessStore>,
    relay: Arc<RelayManager>,
    sync_notify: Arc<Notify>,
    shutdown: CancellationToken,
    sync_timeout: Duration,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut attempt: u32 = 0;
        loop {
            match sync_once_with_parts(&store, &relay, sync_timeout).await {
                Ok(Outcome::Synced) => {
                    attempt = 0;
                    let jitter = rand::random::<u64>() % 60_000;
                    let sleep =
                        tokio::time::sleep(FULL_SYNC_INTERVAL + Duration::from_millis(jitter));
                    tokio::pin!(sleep);
                    tokio::select! {
                        _ = sleep => {}
                        _ = sync_notify.notified() => {}
                        _ = shutdown.cancelled() => break,
                    }
                }
                Ok(Outcome::Idle) => {
                    tokio::select! {
                        _ = sync_notify.notified() => {}
                        _ = tokio::time::sleep(Duration::from_secs(60)) => {}
                        _ = shutdown.cancelled() => break,
                    }
                }
                Err(error) => {
                    tracing::warn!("server sync failed: {error}");
                    let _ = store.set_sync_result(None, Some(&error));
                    attempt = attempt.saturating_add(1);
                    let base = 2u64.saturating_pow(attempt.min(6)).min(60);
                    let jitter = rand::random::<u64>() % 1000;
                    let sleep = tokio::time::sleep(
                        Duration::from_secs(base) + Duration::from_millis(jitter),
                    );
                    tokio::pin!(sleep);
                    tokio::select! {
                        _ = sleep => {}
                        _ = sync_notify.notified() => {}
                        _ = shutdown.cancelled() => break,
                    }
                }
            }
        }
    })
}

async fn sync_with_store_triggered(
    store: &HarnessStore,
    server_url: &str,
    timeout: Duration,
    trigger: SyncTrigger,
) -> Result<ServerRelayInfo, String> {
    let diagnostic = SyncDiagnostic {
        trigger,
        started: Instant::now(),
    };
    let server_url = normalize_server_url(server_url)?;
    let config = store.sync_config()?;
    let Some(stored_url) = config.server_url.as_deref() else {
        return Err("node is not enrolled; run enroll or login first".into());
    };
    if normalize_server_url(stored_url)? != server_url {
        return Err(
            "XGRASS_SERVER_URL does not match this node's enrolled server; re-enroll locally"
                .into(),
        );
    }
    let Some(device_credential) = config.device_credential.as_deref() else {
        return Err("node is not enrolled; run enroll or login first".into());
    };
    let (mut revision, keys) = store.sync_snapshot()?;
    let harness_id = store.harness_id()?;
    let name = config
        .harness_name
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "Xgrass Node".to_string());
    let local_enabled = config.relay_enabled || crate::relay::RelayManager::env_relay_enabled();
    let client =
        http_client(timeout).map_err(|_| diagnostic.failure("prepare", None, false, false))?;
    let mut retried_conflict = false;
    let (status, text) = loop {
        let response = match client
            .post(format!("{server_url}/v1/harness/sync"))
            .bearer_auth(device_credential)
            .json(&json!({
                "harness_id": harness_id,
                "name": name,
                "revision": revision,
                "keys": keys,
                "relay": {
                    "protocol": PROTOCOL,
                    "local_enabled": local_enabled,
                },
            }))
            .send()
            .await
        {
            Ok(response) => response,
            Err(error) => {
                return Err(diagnostic.failure(
                    "send",
                    None,
                    error.is_timeout(),
                    error.is_connect(),
                ));
            }
        };
        let status = response.status();
        let text = match response.text().await {
            Ok(text) => text,
            Err(error) => {
                return Err(diagnostic.failure(
                    "read_body",
                    Some(status.as_u16()),
                    error.is_timeout(),
                    error.is_connect(),
                ));
            }
        };
        if status == reqwest::StatusCode::CONFLICT
            && !retried_conflict
            && sync_error_code(&text).as_deref() == Some("revision_conflict")
        {
            // Local snapshot changed without a revision bump (historically the
            // machine name). The node is source of truth: publish a newer rev.
            retried_conflict = true;
            revision = store.bump_revision()?;
            continue;
        }
        break (status, text);
    };
    if !status.is_success() {
        return Err(diagnostic.failure("http_status", Some(status.as_u16()), false, false));
    }
    let parsed: SyncResponse = match serde_json::from_str(&text) {
        Ok(parsed) => parsed,
        Err(_) => {
            return Err(diagnostic.failure("parse", Some(status.as_u16()), false, false));
        }
    };
    if parsed.accepted_revision < revision {
        return Err(format!(
            "{}: server accepted a lower revision {} than local {}; re-enroll may be required",
            diagnostic.failure("validate", Some(status.as_u16()), false, false),
            parsed.accepted_revision,
            revision
        ));
    }
    store.set_sync_result(Some(parsed.accepted_revision), None)?;
    tracing::debug!(
        stage = "success",
        trigger = trigger.as_str(),
        status = status.as_u16(),
        duration_ms = diagnostic.started.elapsed().as_millis() as u64,
        accepted_revision = parsed.accepted_revision,
        "harness sync request completed"
    );
    Ok(parsed.relay.unwrap_or(ServerRelayInfo {
        protocol: None,
        status: "disabled".to_string(),
        public_origin: None,
        policy_epoch: 0,
        reason_code: Some("unsupported_protocol".to_string()),
        local_enabled: None,
    }))
}

fn sync_error_code(body: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()?
        .get("code")?
        .as_str()
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static LOGIN_ENV_LOCK: Mutex<()> = Mutex::new(());

    fn login_env_keys() -> [&'static str; 3] {
        [
            "XGRASS_SERVER_URL",
            "XGRASS_LOGIN_EMAIL",
            "XGRASS_LOGIN_PASSWORD",
        ]
    }

    #[test]
    fn configured_login_env_reports_absent_incomplete_and_ready() {
        let _guard = LOGIN_ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let saved: Vec<(&str, Option<String>)> = login_env_keys()
            .iter()
            .map(|key| (*key, std::env::var(key).ok()))
            .collect();
        for key in login_env_keys() {
            std::env::remove_var(key);
        }

        assert_eq!(configured_login_env().unwrap(), LoginEnv::Absent);

        std::env::set_var("XGRASS_SERVER_URL", "http://127.0.0.1:3100");
        assert_eq!(configured_login_env().unwrap(), LoginEnv::Absent);
        std::env::remove_var("XGRASS_SERVER_URL");

        std::env::set_var("XGRASS_LOGIN_EMAIL", " user@example.com ");
        match configured_login_env().unwrap() {
            LoginEnv::Incomplete(message) => {
                assert!(message.contains("XGRASS_SERVER_URL"), "{message}");
            }
            other => panic!("expected incomplete login env, got {other:?}"),
        }
        std::env::remove_var("XGRASS_LOGIN_EMAIL");

        std::env::set_var("XGRASS_LOGIN_PASSWORD", "   ");
        assert_eq!(configured_login_env().unwrap(), LoginEnv::Absent);
        std::env::set_var("XGRASS_LOGIN_PASSWORD", "secret-pass");
        match configured_login_env().unwrap() {
            LoginEnv::Incomplete(message) => {
                assert!(message.contains("XGRASS_SERVER_URL"), "{message}");
            }
            other => panic!("expected incomplete login env, got {other:?}"),
        }

        std::env::set_var("XGRASS_SERVER_URL", "http://127.0.0.1:3100/");
        std::env::set_var("XGRASS_LOGIN_EMAIL", " user@example.com ");
        assert_eq!(
            configured_login_env().unwrap(),
            LoginEnv::Ready {
                url: "http://127.0.0.1:3100".into(),
                email: "user@example.com".into(),
                password: "secret-pass".into(),
            }
        );

        for (key, value) in saved {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }

    #[tokio::test]
    async fn login_with_session_token_rejects_empty_token() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::keys::HarnessStore::open(dir.path()).unwrap();
        let error = login_with_session_token(&store, "http://127.0.0.1:3100", "   ", None)
            .await
            .unwrap_err();
        assert!(
            error.contains("session token"),
            "expected empty-token error, got {error}"
        );
    }

    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::body::Body;
    use axum::extract::State;
    use axum::http::header;
    use axum::response::Response;
    use axum::routing::post;
    use axum::Router;

    #[derive(Clone)]
    enum TestAction {
        DelayHeaders {
            delay: Duration,
            body: String,
        },
        DelayBody {
            delay: Duration,
            body: String,
        },
        Respond {
            status: u16,
            body: String,
        },
        Accept {
            revision: i64,
            relay: serde_json::Value,
        },
    }

    #[derive(Clone)]
    struct TestSyncState {
        actions: Arc<Mutex<VecDeque<TestAction>>>,
        requests: Arc<AtomicUsize>,
    }

    fn test_sync_response(status: u16, body: String) -> Response {
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .expect("build test response")
    }

    async fn test_sync_handler(
        State(state): State<TestSyncState>,
        _body: axum::body::Bytes,
    ) -> Response {
        state.requests.fetch_add(1, Ordering::SeqCst);
        let action = state.actions.lock().unwrap().pop_front();
        let Some(action) = action else {
            return test_sync_response(500, r#"{"code":"script_exhausted"}"#.to_string());
        };
        match action {
            TestAction::DelayHeaders { delay, body } => {
                tokio::time::sleep(delay).await;
                test_sync_response(200, body)
            }
            TestAction::DelayBody { delay, body } => {
                let stream = futures::stream::once(async move {
                    tokio::time::sleep(delay).await;
                    Ok::<_, std::io::Error>(axum::body::Bytes::from(body))
                });
                Response::builder()
                    .status(200)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from_stream(stream))
                    .expect("build delayed body response")
            }
            TestAction::Respond { status, body } => test_sync_response(status, body),
            TestAction::Accept { revision, relay } => test_sync_response(
                200,
                json!({"accepted_revision": revision, "relay": relay}).to_string(),
            ),
        }
    }

    struct TestSyncServer {
        base_url: String,
        port: u16,
        requests: Arc<AtomicUsize>,
        cancel: CancellationToken,
        task: tokio::task::JoinHandle<()>,
    }

    impl TestSyncServer {
        async fn stop(self) -> u16 {
            self.cancel.cancel();
            let mut task = self.task;
            if tokio::time::timeout(Duration::from_secs(2), &mut task)
                .await
                .is_err()
            {
                task.abort();
                let _ = task.await;
            }
            self.port
        }
    }

    async fn start_test_sync_server(actions: Vec<TestAction>) -> TestSyncServer {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test sync server");
        let port = listener.local_addr().expect("test server addr").port();
        let requests = Arc::new(AtomicUsize::new(0));
        let state = TestSyncState {
            actions: Arc::new(Mutex::new(actions.into())),
            requests: requests.clone(),
        };
        let router = Router::new()
            .route("/v1/harness/sync", post(test_sync_handler))
            .with_state(state);
        let cancel = CancellationToken::new();
        let shutdown = cancel.clone();
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    shutdown.cancelled().await;
                })
                .await;
        });
        TestSyncServer {
            base_url: format!("http://127.0.0.1:{port}"),
            port,
            requests,
            cancel,
            task,
        }
    }

    fn enrolled_test_store(
        server_url: &str,
        marker: &str,
    ) -> (tempfile::TempDir, Arc<HarnessStore>) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = HarnessStore::open(dir.path()).expect("open test store");
        store
            .save_enrollment(
                server_url,
                &format!("xgd_synthetic_{marker}"),
                "Sync Transport Test",
            )
            .expect("save synthetic enrollment");
        (dir, Arc::new(store))
    }

    async fn wait_for_sync(label: &str, timeout: Duration, mut condition: impl FnMut() -> bool) {
        let started = Instant::now();
        while !condition() {
            assert!(started.elapsed() < timeout, "timed out waiting for {label}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    #[tokio::test]
    async fn sync_transport_delayed_headers_classified_and_safe() {
        let marker = "SYNC_TRANSPORT_MARKER_HEADERS_7f3a";
        let server = start_test_sync_server(vec![TestAction::DelayHeaders {
            delay: Duration::from_millis(800),
            body: format!(r#"{{"accepted_revision":1,"marker":"{marker}"}}"#),
        }])
        .await;
        let (_dir, store) = enrolled_test_store(&server.base_url, marker);
        let result = tokio::time::timeout(
            Duration::from_secs(3),
            sync_with_store_triggered(
                &store,
                &server.base_url,
                Duration::from_millis(150),
                SyncTrigger::Direct,
            ),
        )
        .await
        .expect("outer timeout");
        let error = result.expect_err("delayed headers must fail");
        assert!(error.contains("stage=send"), "{error}");
        assert!(error.contains("timeout=true"), "{error}");
        assert!(error.contains("connect=false"), "{error}");
        assert!(error.contains("trigger=direct"), "{error}");
        assert!(!error.contains(marker), "{error}");
        let config = store.sync_config().unwrap();
        assert_eq!(config.last_synced_revision, None);
        assert_eq!(server.requests.load(Ordering::SeqCst), 1);
        let port = server.stop().await;
        let _ = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("test server port released");
    }

    #[tokio::test]
    async fn sync_transport_delayed_body_classified_and_safe() {
        let marker = "SYNC_TRANSPORT_MARKER_BODY_5c1e";
        let server = start_test_sync_server(vec![TestAction::DelayBody {
            delay: Duration::from_millis(800),
            body: format!(r#"{{"accepted_revision":2,"marker":"{marker}"}}"#),
        }])
        .await;
        let (_dir, store) = enrolled_test_store(&server.base_url, marker);
        let result = tokio::time::timeout(
            Duration::from_secs(3),
            sync_with_store_triggered(
                &store,
                &server.base_url,
                Duration::from_millis(150),
                SyncTrigger::Direct,
            ),
        )
        .await
        .expect("outer timeout");
        let error = result.expect_err("delayed body must fail");
        assert!(error.contains("stage=read_body"), "{error}");
        assert!(error.contains("status=200"), "{error}");
        assert!(error.contains("timeout=true"), "{error}");
        assert!(error.contains("connect=false"), "{error}");
        assert!(!error.contains(marker), "{error}");
        let config = store.sync_config().unwrap();
        assert_eq!(config.last_synced_revision, None);
        let port = server.stop().await;
        let _ = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("test server port released");
    }

    #[tokio::test]
    async fn sync_transport_http_rejection_classified_and_safe() {
        let marker = "SYNC_TRANSPORT_MARKER_REJECT_a42d";
        let server = start_test_sync_server(vec![TestAction::Respond {
            status: 401,
            body: format!(r#"{{"code":"unauthorized","message":"{marker}","marker":"{marker}"}}"#),
        }])
        .await;
        let (_dir, store) = enrolled_test_store(&server.base_url, marker);
        let result = tokio::time::timeout(
            Duration::from_secs(3),
            sync_with_store_triggered(
                &store,
                &server.base_url,
                Duration::from_millis(500),
                SyncTrigger::Direct,
            ),
        )
        .await
        .expect("outer timeout");
        let error = result.expect_err("HTTP rejection must fail");
        assert!(error.contains("stage=http_status"), "{error}");
        assert!(error.contains("status=401"), "{error}");
        assert!(error.contains("timeout=false"), "{error}");
        assert!(error.contains("connect=false"), "{error}");
        assert!(!error.contains(marker), "{error}");
        assert_eq!(store.sync_config().unwrap().last_synced_revision, None);
        let port = server.stop().await;
        let _ = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("test server port released");
    }

    #[tokio::test]
    async fn sync_transport_invalid_json_classified_and_safe() {
        let marker = "SYNC_TRANSPORT_MARKER_PARSE_b78c";
        let server = start_test_sync_server(vec![TestAction::Respond {
            status: 200,
            body: format!(r#"{{"accepted_revision":"{marker}""#),
        }])
        .await;
        let (_dir, store) = enrolled_test_store(&server.base_url, marker);
        let result = tokio::time::timeout(
            Duration::from_secs(3),
            sync_with_store_triggered(
                &store,
                &server.base_url,
                Duration::from_millis(500),
                SyncTrigger::Direct,
            ),
        )
        .await
        .expect("outer timeout");
        let error = result.expect_err("invalid JSON must fail");
        assert!(error.contains("stage=parse"), "{error}");
        assert!(error.contains("status=200"), "{error}");
        assert!(error.contains("timeout=false"), "{error}");
        assert!(error.contains("connect=false"), "{error}");
        assert!(!error.contains(marker), "{error}");
        assert_eq!(store.sync_config().unwrap().last_synced_revision, None);
        let port = server.stop().await;
        let _ = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("test server port released");
    }

    #[tokio::test]
    async fn sync_transport_revision_conflict_retried_once() {
        let server = start_test_sync_server(vec![
            TestAction::Respond {
                status: 409,
                body: r#"{"code":"revision_conflict","message":"same revision"}"#.to_string(),
            },
            TestAction::Respond {
                status: 200,
                body: r#"{"accepted_revision":2}"#.to_string(),
            },
        ])
        .await;
        let (_dir, store) = enrolled_test_store(&server.base_url, "conflict-marker");
        let before = store.revision().unwrap();
        let result = tokio::time::timeout(
            Duration::from_secs(3),
            sync_with_store_triggered(
                &store,
                &server.base_url,
                Duration::from_millis(500),
                SyncTrigger::Direct,
            ),
        )
        .await
        .expect("outer timeout")
        .expect("revision conflict should recover");
        assert_eq!(result.status, "disabled");
        assert_eq!(store.revision().unwrap(), before + 1);
        assert_eq!(store.sync_config().unwrap().last_synced_revision, Some(2));
        assert_eq!(server.requests.load(Ordering::SeqCst), 2);
        let port = server.stop().await;
        let _ = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("test server port released");
    }

    #[tokio::test]
    async fn sync_transport_lower_revision_rejected() {
        let server = start_test_sync_server(vec![TestAction::Respond {
            status: 200,
            body: r#"{"accepted_revision":0}"#.to_string(),
        }])
        .await;
        let (_dir, store) = enrolled_test_store(&server.base_url, "lower-revision-marker");
        let local_revision = store.revision().unwrap();
        let result = tokio::time::timeout(
            Duration::from_secs(3),
            sync_with_store_triggered(
                &store,
                &server.base_url,
                Duration::from_millis(500),
                SyncTrigger::Direct,
            ),
        )
        .await
        .expect("outer timeout");
        let error = result.expect_err("lower revision must be rejected");
        assert!(error.contains("stage=validate"), "{error}");
        assert!(
            error.contains(&format!("lower revision 0 than local {local_revision}")),
            "{error}"
        );
        assert_eq!(store.sync_config().unwrap().last_synced_revision, None);
        let port = server.stop().await;
        let _ = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("test server port released");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sync_transport_loop_recovers_after_timeout() {
        let marker = "SYNC_TRANSPORT_MARKER_LOOP_9d2b";
        let relay_payload = json!({
            "protocol": PROTOCOL,
            "status": "ready",
            "public_origin": "https://nodes.example.com/n/xgrass-sync-test",
            "policy_epoch": 3,
            "local_enabled": true
        });
        let server = start_test_sync_server(vec![
            TestAction::DelayHeaders {
                delay: Duration::from_millis(800),
                body: format!(r#"{{"accepted_revision":99,"marker":"{marker}"}}"#),
            },
            TestAction::Accept {
                revision: 7,
                relay: relay_payload,
            },
        ])
        .await;
        let (_dir, store) = enrolled_test_store(&server.base_url, marker);
        let relay = Arc::new(RelayManager::new());
        relay.set_server_info(ServerRelayInfo {
            protocol: Some(PROTOCOL.to_string()),
            status: "offline".to_string(),
            public_origin: None,
            policy_epoch: 1,
            reason_code: None,
            local_enabled: Some(true),
        });
        let sync_notify = Arc::new(Notify::new());
        let shutdown = CancellationToken::new();
        let task = spawn_sync_loop_parts(
            store.clone(),
            relay.clone(),
            sync_notify.clone(),
            shutdown.clone(),
            Duration::from_millis(150),
        );

        wait_for_sync("first sync failure", Duration::from_secs(3), || {
            store
                .sync_config()
                .ok()
                .and_then(|config| config.last_sync_error)
                .is_some()
        })
        .await;
        let failed = store.sync_config().unwrap();
        let error = failed.last_sync_error.expect("persisted error");
        assert!(error.contains("stage=send"), "{error}");
        assert!(error.contains("timeout=true"), "{error}");
        assert!(!error.contains(marker), "{error}");
        assert_eq!(failed.last_synced_revision, None);
        assert_eq!(
            relay.server_info().and_then(|info| info.public_origin),
            None
        );
        assert_eq!(server.requests.load(Ordering::SeqCst), 1);

        sync_notify.notify_one();
        wait_for_sync("recovered sync", Duration::from_secs(3), || {
            store.sync_config().ok().is_some_and(|config| {
                config.last_sync_error.is_none() && config.last_synced_revision == Some(7)
            })
        })
        .await;
        let recovered = store.sync_config().unwrap();
        assert_eq!(recovered.last_synced_revision, Some(7));
        assert_eq!(recovered.last_sync_error, None);
        let info = relay.server_info().expect("refreshed relay server info");
        assert_eq!(info.status, "ready");
        assert_eq!(info.policy_epoch, 3);
        assert_eq!(
            info.public_origin.as_deref(),
            Some("https://nodes.example.com/n/xgrass-sync-test")
        );
        assert_eq!(server.requests.load(Ordering::SeqCst), 2);
        assert!(!task.is_finished(), "sync loop must stay running");

        shutdown.cancel();
        tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .expect("sync loop shutdown")
            .expect("sync loop join");
        let port = server.stop().await;
        let _ = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("test server port released");
    }
}
