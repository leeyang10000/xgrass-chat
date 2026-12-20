//! Optional outbound sync from a node to a self-hosted Server.
//!
//! Nothing leaves the machine unless `XGRASS_SERVER_URL` is explicitly set AND
//! this node has a stored device credential (`xgd_`), from either an account
//! `login server` or a one-time enroll code. Server offline never blocks local
//! startup or CRUD.

use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use crate::keys::HarnessStore;
use crate::state::HostState;

const FULL_SYNC_INTERVAL: Duration = Duration::from_secs(5 * 60);
const ENROLL_TIMEOUT: Duration = Duration::from_secs(20);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(30);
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
        // `XGRASS_SERVER_URL` alone is the legacy sync/enroll-code setup;
        // account login is only requested by the login variables.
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

/// Exchange an existing desktop session bearer for a node device credential
/// (`xgd_`), persist it and run the initial sync. The caller keeps its session
/// alive; this never calls `/v1/auth/login` or `/v1/auth/logout`.
async fn harness_login_and_sync(
    client: &reqwest::Client,
    store: &HarnessStore,
    server_url: &str,
    harness_id: &str,
    harness_name: &str,
    session_token: &str,
) -> Result<Option<crate::frpc::FrpConfig>, String> {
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
    sync_with_store(store, server_url).await
}

pub async fn login_with_store(
    store: &HarnessStore,
    server_url: &str,
    email: &str,
    password: &str,
    name: Option<String>,
) -> Result<serde_json::Value, String> {
    login_with_store_inner(store, server_url, email, password, name)
        .await
        .map(|(value, _frp)| value)
}

pub async fn login_with_store_inner(
    store: &HarnessStore,
    server_url: &str,
    email: &str,
    password: &str,
    name: Option<String>,
) -> Result<(serde_json::Value, Option<crate::frpc::FrpConfig>), String> {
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
        let frp = sync_with_store(store, &server_url).await?;
        let harness_name = config
            .harness_name
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "Xgrass Node".to_string());
        let _ = std::env::remove_var("XGRASS_LOGIN_PASSWORD");
        return Ok((
            json!({
                "harness_id": harness_id,
                "harness_name": harness_name,
                "server_url": server_url,
                "enrolled": true,
            }),
            frp,
        ));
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
    let frp = result?;

    Ok((
        json!({
            "harness_id": harness_id,
            "harness_name": harness_name,
            "server_url": server_url,
            "enrolled": true,
        }),
        frp,
    ))
}

/// Enroll this node using an already authenticated desktop session token.
/// Unlike [`login_with_store`] this neither creates a session nor logs out the
/// caller's session, so the UI stays signed in for `GET /v1/keys`.
pub async fn login_with_session_token(
    store: &HarnessStore,
    server_url: &str,
    session_token: &str,
    name: Option<String>,
) -> Result<serde_json::Value, String> {
    login_with_session_token_inner(store, server_url, session_token, name)
        .await
        .map(|(value, _frp)| value)
}

pub async fn login_with_session_token_inner(
    store: &HarnessStore,
    server_url: &str,
    session_token: &str,
    name: Option<String>,
) -> Result<(serde_json::Value, Option<crate::frpc::FrpConfig>), String> {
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
        let frp = sync_with_store(store, &server_url).await?;
        let harness_name = config
            .harness_name
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "Xgrass Node".to_string());
        return Ok((
            json!({
                "harness_id": harness_id,
                "harness_name": harness_name,
                "server_url": server_url,
                "enrolled": true,
            }),
            frp,
        ));
    }

    let harness_name = resolve_harness_name(name);
    let client = http_client(LOGIN_TIMEOUT)?;
    let frp = harness_login_and_sync(
        &client,
        store,
        &server_url,
        &harness_id,
        &harness_name,
        session_token,
    )
    .await?;
    Ok((
        json!({
            "harness_id": harness_id,
            "harness_name": harness_name,
            "server_url": server_url,
            "enrolled": true,
        }),
        frp,
    ))
}

pub async fn enroll_with_store(
    store: &HarnessStore,
    server_url: &str,
    enroll_code: &str,
    name: Option<String>,
) -> Result<serde_json::Value, String> {
    enroll_with_store_inner(store, server_url, enroll_code, name)
        .await
        .map(|(value, _frp)| value)
}

pub async fn enroll_with_store_inner(
    store: &HarnessStore,
    server_url: &str,
    enroll_code: &str,
    name: Option<String>,
) -> Result<(serde_json::Value, Option<crate::frpc::FrpConfig>), String> {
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
    let frp = match sync_with_store(store, &server_url).await {
        Ok(frp) => frp,
        Err(error) => {
            tracing::warn!("initial post-enrollment sync failed (will retry): {error}");
            None
        }
    };
    Ok((
        json!({
            "harness_id": harness_id,
            "harness_name": harness_name,
            "server_url": server_url,
            "enrolled": true,
        }),
        frp,
    ))
}

pub async fn enroll_node(
    state: &HostState,
    server_url: &str,
    enroll_code: &str,
    name: Option<String>,
) -> Result<serde_json::Value, String> {
    let (value, frp) = enroll_with_store_inner(&state.store, server_url, enroll_code, name).await?;
    apply_frp_result(state, frp).await;
    Ok(value)
}

pub async fn login_node_with_session_token(
    state: &HostState,
    server_url: &str,
    session_token: &str,
    name: Option<String>,
) -> Result<serde_json::Value, String> {
    let (value, frp) =
        login_with_session_token_inner(&state.store, server_url, session_token, name).await?;
    apply_frp_result(state, frp).await;
    Ok(value)
}

async fn apply_frp_result(state: &HostState, frp: Option<crate::frpc::FrpConfig>) {
    if !state.frp_authorized() {
        state.frpc.apply(None).await;
        return;
    }
    state.frpc.apply(frp).await;
}

/// Run one sync and hand the returned FRP config to the live manager.
pub async fn sync_now(state: &HostState) -> Result<(), String> {
    match sync_once(state).await? {
        Outcome::Synced | Outcome::Idle => Ok(()),
    }
}

const FRP_REFRESH_INTERVAL_MIN_MS: u64 = 1000;

fn frp_refresh_interval() -> Duration {
    let ms = std::env::var("XGRASS_FRP_REFRESH_MS")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|value| *value >= FRP_REFRESH_INTERVAL_MIN_MS)
        .unwrap_or(20_000);
    Duration::from_millis(ms)
}

/// Spawn the background sync task and the lightweight FRP refresh loop. The
/// refresh loop adds no outbound traffic unless the local opt-in is enabled.
pub fn spawn_sync_loop(state: HostState) {
    {
        let refresh_state = state.clone();
        tokio::spawn(async move {
            let interval = frp_refresh_interval();
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(interval) => {}
                    _ = refresh_state.sync_notify.notified() => {}
                    _ = refresh_state.shutdown.cancelled() => break,
                }
                if refresh_state.shutdown.is_cancelled() {
                    break;
                }
                if !refresh_state.frp_authorized() {
                    continue;
                }
                if let Err(error) = refresh_frp_once(&refresh_state).await {
                    tracing::warn!("FRP status refresh failed: {error}");
                }
            }
        });
    }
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

async fn effective_server_url(state: &HostState) -> Result<Option<String>, String> {
    let config = state.store.sync_config()?;
    let Some(stored_url) = config.server_url.as_deref() else {
        return Ok(None);
    };
    let stored = normalize_server_url(stored_url)?;
    if let Some(env_url) = configured_server_url()? {
        if env_url != stored {
            state.frpc.stop().await;
            return Err(
                "XGRASS_SERVER_URL does not match this node's enrolled server; tunnel stopped and re-enroll locally required"
                    .into(),
            );
        }
    }
    Ok(Some(stored))
}

async fn sync_once(state: &HostState) -> Result<Outcome, String> {
    let Some(stored_url) = effective_server_url(state).await? else {
        return Ok(Outcome::Idle);
    };
    let config = state.store.sync_config()?;
    if config.device_credential.is_none() {
        return Ok(Outcome::Idle);
    }
    let frp = sync_with_store(&state.store, &stored_url).await?;
    if !state.frp_authorized() {
        state.frpc.apply(None).await;
    } else {
        state.frpc.apply(frp).await;
    }
    Ok(Outcome::Synced)
}

async fn refresh_frp_once(state: &HostState) -> Result<(), String> {
    let Some(stored_url) = effective_server_url(state).await? else {
        return Ok(());
    };
    let config = state.store.sync_config()?;
    let Some(device_credential) = config.device_credential.as_deref() else {
        return Ok(());
    };
    let harness_id = state.store.harness_id()?;
    let client = http_client(SYNC_TIMEOUT)?;
    let response = client
        .post(format!("{stored_url}/v1/harness/frp/refresh"))
        .bearer_auth(device_credential)
        .json(&json!({ "harness_id": harness_id }))
        .send()
        .await
        .map_err(|error| format!("FRP refresh request failed: {error}"))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if status.as_u16() == 404 {
        // Older Server without the frp_http_v1 refresh endpoint: leave any
        // existing state untouched, never publish a guessed endpoint.
        return Ok(());
    }
    if !status.is_success() {
        return Err(format!(
            "FRP refresh rejected ({status}): {}",
            response_error_message(&text, status)
        ));
    }
    #[derive(Debug, Deserialize)]
    struct RefreshResponse {
        #[serde(default)]
        frp: Option<crate::frpc::FrpConfig>,
        #[serde(default)]
        ready: bool,
        #[serde(default)]
        status: Option<String>,
    }
    let parsed: RefreshResponse = serde_json::from_str(&text)
        .map_err(|error| format!("invalid FRP refresh response: {error}"))?;
    let frp = parsed.frp.filter(|config| {
        config.protocol.as_deref() == Some(crate::frpc::FRP_PROTOCOL)
            && crate::frpc::is_supported_config(config)
    });
    if !state.frp_authorized() || frp.is_none() {
        state
            .frpc
            .apply_with_server_status(None, Some(false), parsed.status)
            .await;
        return Ok(());
    }
    state
        .frpc
        .apply_with_server_status(frp, Some(parsed.ready), parsed.status)
        .await;
    Ok(())
}

async fn sync_with_store(
    store: &HarnessStore,
    server_url: &str,
) -> Result<Option<crate::frpc::FrpConfig>, String> {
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
    let (revision, keys) = store.sync_snapshot()?;
    let harness_id = store.harness_id()?;
    let name = config
        .harness_name
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "Xgrass Node".to_string());
    let local_enabled = crate::frpc::env_frp_authorized() || config.frp_authorized;
    let client = http_client(SYNC_TIMEOUT)?;
    let response = client
        .post(format!("{server_url}/v1/harness/sync"))
        .bearer_auth(device_credential)
        .json(&json!({
            "harness_id": harness_id,
            "name": name,
            "revision": revision,
            "keys": keys,
            "frp": {
                "protocol": crate::frpc::FRP_PROTOCOL,
                "local_enabled": local_enabled,
            },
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
    store.set_sync_result(Some(parsed.accepted_revision), None)?;
    let frp = parsed.frp.filter(|config| {
        config.protocol.as_deref() == Some(crate::frpc::FRP_PROTOCOL)
            && crate::frpc::is_supported_config(config)
    });
    Ok(frp)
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

        // Legacy sync / enroll-code configuration (URL only) is not a login request.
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
}
