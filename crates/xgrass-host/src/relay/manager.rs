//! Outbound native relay manager: local opt-in persistence, coordinator loop,
//! private loopback listener lifecycle and observability status. Kept fully
//! in-process with no external tunnel process manager.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use xgrass_relay_protocol::{parse_public_node_base, PROTOCOL};

use crate::state::HostState;
use crate::sync::normalize_server_url;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerRelayInfo {
    #[serde(default)]
    pub protocol: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub public_origin: Option<String>,
    #[serde(default)]
    pub policy_epoch: u64,
    #[serde(default)]
    pub reason_code: Option<String>,
    #[serde(default)]
    pub local_enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RelayStatusView {
    pub enabled: bool,
    pub effective: bool,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_origin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_connected_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<String>,
    pub managed_by_env: bool,
}

#[derive(Default)]
struct Inner {
    enabled: bool,
    managed_by_env: bool,
    initialized: bool,
    bound_server_url: Option<String>,
    bound_harness_id: Option<String>,
    server: Option<ServerRelayInfo>,
    status: String,
    reason_code: Option<String>,
    effective: bool,
    public_origin: Option<String>,
    last_connected_at: Option<String>,
    retry_at: Option<String>,
}

pub struct RelayManager {
    inner: Mutex<Inner>,
    notify: Arc<Notify>,
    sync_notify: Mutex<Option<Arc<Notify>>>,
    current_cancel: Mutex<Option<CancellationToken>>,
    current_listener: Mutex<Option<ListenerRuntime>>,
}

struct ListenerRuntime {
    port: u16,
    cancel: CancellationToken,
}

impl Default for RelayManager {
    fn default() -> Self {
        Self::new()
    }
}

impl RelayManager {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                status: "disabled".to_string(),
                ..Default::default()
            }),
            notify: Arc::new(Notify::new()),
            sync_notify: Mutex::new(None),
            current_cancel: Mutex::new(None),
            current_listener: Mutex::new(None),
        }
    }

    pub fn notify(&self) {
        self.notify.notify_one();
    }

    /// Bind the host sync wake-up used on relay ready/offline transitions.
    pub fn bind_sync_notify(&self, notify: Arc<Notify>) {
        if let Ok(mut slot) = self.sync_notify.lock() {
            *slot = Some(notify);
        }
    }

    fn wake_sync(&self) {
        let notify = self
            .sync_notify
            .lock()
            .ok()
            .and_then(|slot| slot.clone());
        if let Some(notify) = notify {
            notify.notify_one();
        }
    }

    pub fn env_relay_enabled() -> bool {
        std::env::var("XGRASS_RELAY_ENABLED")
            .map(|value| {
                matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes" | "on"
                )
            })
            .unwrap_or(false)
    }

    pub fn env_web_origin() -> String {
        std::env::var("XGRASS_RELAY_WEB_ORIGIN")
            .ok()
            .map(|value| value.trim().trim_end_matches('/').to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "https://chat.example.com".to_string())
    }

    pub fn trusted_node_suffix() -> String {
        std::env::var("XGRASS_RELAY_NODE_DOMAIN_SUFFIX")
            .ok()
            .map(|value| value.trim().trim_matches('.').to_ascii_lowercase())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "chat-nodes.example.com".to_string())
    }

    /// Attach the live host state and start the single coordinator loop.
    pub fn attach_state(self: &Arc<Self>, state: HostState) {
        self.bind_sync_notify(state.sync_notify.clone());
        {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            if inner.initialized {
                return;
            }
            inner.initialized = true;
            let env_enabled = Self::env_relay_enabled();
            inner.managed_by_env = env_enabled;
            if env_enabled {
                inner.enabled = true;
                inner.bound_server_url = state
                    .store
                    .sync_config()
                    .ok()
                    .and_then(|cfg| cfg.server_url)
                    .and_then(|url| normalize_server_url(&url).ok());
                inner.bound_harness_id = Some(state.harness_id.clone());
            } else if let Ok(cfg) = state.store.sync_config() {
                inner.enabled = cfg.relay_enabled;
                inner.bound_server_url = cfg.relay_bound_server_url.clone();
                inner.bound_harness_id = cfg.relay_bound_harness_id.clone();
                if cfg.relay_pending_enabled.is_some() {
                    inner.status = "connecting".to_string();
                }
            }
        }
        let manager = self.clone();
        tokio::spawn(async move {
            coordinator(manager, state).await;
        });
        self.notify();
    }

    pub fn status_view(&self) -> RelayStatusView {
        let inner = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        RelayStatusView {
            enabled: inner.enabled,
            effective: inner.effective,
            status: inner.status.clone(),
            reason_code: inner.reason_code.clone(),
            public_origin: inner.public_origin.clone(),
            last_connected_at: inner.last_connected_at.clone(),
            retry_at: inner.retry_at.clone(),
            managed_by_env: inner.managed_by_env,
        }
    }

    pub fn enabled(&self) -> bool {
        self.inner
            .lock()
            .map(|inner| inner.enabled)
            .unwrap_or(false)
    }

    pub fn public_origin(&self) -> Option<String> {
        self.inner
            .lock()
            .ok()
            .and_then(|inner| inner.public_origin.clone())
    }

    pub fn is_active(&self) -> bool {
        self.inner
            .lock()
            .map(|inner| inner.status == "ready")
            .unwrap_or(false)
    }

    /// Explicit user toggle via local management API. Persists the bound
    /// intent first, stops local resources immediately when disabling and
    /// wakes the coordinator to perform the acknowledged Server PUT.
    pub async fn set_enabled(
        self: &Arc<Self>,
        state: &HostState,
        enabled: bool,
    ) -> Result<RelayStatusView, String> {
        {
            let inner = self.inner.lock().map_err(|_| "relay locked")?;
            if inner.managed_by_env {
                return Err(
                    "managed_by_env: relay is managed by XGRASS_RELAY_ENABLED in this deployment"
                        .into(),
                );
            }
        }
        let config = state.store.sync_config()?;
        let Some(server_url) = config.server_url.as_deref() else {
            return Err(
                "enrollment_required: enroll or log in to a Server before enabling relay".into(),
            );
        };
        let server_url = normalize_server_url(server_url)?;
        let Some(device_credential) = config.device_credential.as_deref() else {
            return Err("enrollment_required: device credential is missing".into());
        };
        if device_credential.trim().is_empty() {
            return Err("enrollment_required: device credential is missing".into());
        }
        state
            .store
            .set_relay_desired(enabled, &server_url, &state.harness_id, Some(enabled))?;
        let previous_status;
        {
            let mut inner = self.inner.lock().map_err(|_| "relay locked")?;
            previous_status = inner.status.clone();
            inner.enabled = enabled;
            inner.bound_server_url = Some(server_url);
            inner.bound_harness_id = Some(state.harness_id.clone());
            if !enabled {
                // Local close wins immediately over any in-flight response.
                inner.status = "disabled".to_string();
                inner.reason_code = None;
                inner.effective = false;
                inner.public_origin = None;
                inner.retry_at = None;
            } else {
                inner.status = "connecting".to_string();
                inner.reason_code = None;
                inner.effective = false;
            }
        }
        if previous_status == "ready" && (!enabled || self.status_view().status != "ready") {
            self.wake_sync();
        }
        if !enabled {
            self.cancel_current();
            self.stop_listener(state).await;
            state.set_relay_public_origin(None);
        }
        self.notify();
        Ok(self.status_view())
    }

    pub fn cancel_current(&self) {
        if let Ok(slot) = self.current_cancel.lock() {
            if let Some(token) = slot.as_ref() {
                token.cancel();
            }
        }
    }

    pub fn set_server_info(&self, info: ServerRelayInfo) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.server = Some(info);
        }
        self.notify();
    }

    pub fn server_info(&self) -> Option<ServerRelayInfo> {
        self.inner
            .lock()
            .ok()
            .and_then(|inner| inner.server.clone())
    }

    pub fn set_state(
        &self,
        status: &str,
        reason: Option<String>,
        effective: bool,
        public_origin: Option<String>,
    ) {
        let left_ready = if let Ok(mut inner) = self.inner.lock() {
            let was_ready = inner.status == "ready";
            inner.status = status.to_string();
            inner.reason_code = reason;
            inner.effective = effective;
            if public_origin.is_some() {
                inner.public_origin = public_origin;
            }
            was_ready && inner.status != "ready"
        } else {
            false
        };
        if left_ready {
            self.wake_sync();
        }
    }

    pub fn mark_connected(&self, public_origin: Option<String>) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.status = "ready".to_string();
            inner.reason_code = None;
            inner.effective = true;
            inner.retry_at = None;
            inner.last_connected_at =
                Some(chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string());
            if public_origin.is_some() {
                inner.public_origin = public_origin;
            }
        }
        self.wake_sync();
    }

    pub fn set_retry_at(&self, retry_at: Option<String>) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.retry_at = retry_at;
        }
    }

    async fn start_listener(
        self: &Arc<Self>,
        state: &HostState,
    ) -> Result<(u16, String, CancellationToken), String> {
        if let Ok(slot) = self.current_listener.lock() {
            if let Some(existing) = slot.as_ref() {
                if let Some(token) = state.relay_listener_token() {
                    return Ok((existing.port, token, existing.cancel.clone()));
                }
            }
        }
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|error| format!("bind relay listener failed: {error}"))?;
        let local = listener
            .local_addr()
            .map_err(|error| format!("relay listener address failed: {error}"))?;
        let token = format!("xgrl_{}", crate::keys::random_token(""));
        state.set_relay_listener_token(Some(token.clone()));
        if let Ok(mut port_slot) = state.tunnel_port.lock() {
            *port_slot = Some(local.port());
        }
        let cancel = CancellationToken::new();
        let router = crate::router::build_relay_tunnel_router(state.clone(), token.clone());
        let shutdown = cancel.clone();
        tokio::spawn(async move {
            let result = axum::serve(listener, router.into_make_service())
                .with_graceful_shutdown(async move {
                    shutdown.cancelled().await;
                })
                .await;
            if let Err(error) = result {
                tracing::warn!("host relay listener stopped: {error}");
            }
        });
        tracing::info!(
            "xgrass-harness dedicated relay business listener on http://127.0.0.1:{}",
            local.port()
        );
        if let Ok(mut slot) = self.current_listener.lock() {
            *slot = Some(ListenerRuntime {
                port: local.port(),
                cancel: cancel.clone(),
            });
        }
        Ok((local.port(), token, cancel))
    }

    async fn stop_listener(&self, state: &HostState) {
        let existing = self
            .current_listener
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(listener) = existing {
            listener.cancel.cancel();
            let _ = tokio::time::sleep(Duration::from_millis(50)).await;
        }
        state.set_relay_listener_token(None);
        if let Ok(mut port_slot) = state.tunnel_port.lock() {
            *port_slot = None;
        }
    }

    pub fn clear_listener_state_for_tests(&self) {
        if let Ok(mut slot) = self.current_listener.lock() {
            *slot = None;
        }
    }
}

fn backoff_delay(attempt: u32) -> Duration {
    let cap = 60u64.min(1u64 << attempt.min(6));
    let jitter = rand::random::<u64>() % cap.max(1);
    Duration::from_secs((1 + jitter).min(60))
}

async fn sleep_or_notify(
    manager: &Arc<RelayManager>,
    state: &HostState,
    duration: Option<Duration>,
) {
    let sleep = async {
        match duration {
            Some(duration) => tokio::time::sleep(duration).await,
            None => std::future::pending::<()>().await,
        }
    };
    tokio::select! {
        _ = sleep => {}
        _ = manager.notify.notified() => {}
        _ = state.shutdown.cancelled() => {}
    }
}

async fn put_relay_toggle(
    state: &HostState,
    server_url: &str,
    device_credential: &str,
    enabled: bool,
    expected_epoch: u64,
) -> Result<ServerRelayInfo, PutRelayError> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .map_err(|_| PutRelayError::Network)?;
    let response = client
        .put(format!("{server_url}/v1/harness/relay"))
        .bearer_auth(device_credential)
        .json(&json!({ "enabled": enabled, "expected_epoch": expected_epoch }))
        .send()
        .await
        .map_err(|_| PutRelayError::Network)?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if status.as_u16() == 409 {
        return Err(PutRelayError::Conflict);
    }
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(PutRelayError::Denied(
            serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|value| {
                    value
                        .get("code")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_else(|| "remote_denied".to_string()),
        ));
    }
    if !status.is_success() {
        return Err(PutRelayError::Network);
    }
    let parsed: Value = serde_json::from_str(&text).map_err(|_| PutRelayError::Network)?;
    let relay = parsed.get("relay").cloned().unwrap_or(parsed);
    serde_json::from_value(relay).map_err(|_| PutRelayError::Network)
}

enum PutRelayError {
    Network,
    Conflict,
    Denied(String),
}

async fn coordinator(manager: Arc<RelayManager>, state: HostState) {
    let mut attempt: u32 = 0;
    loop {
        if state.shutdown.is_cancelled() {
            manager.cancel_current();
            manager.stop_listener(&state).await;
            state.set_relay_public_origin(None);
            return;
        }
        let (desired, managed, pending, bound_url, bound_harness) = {
            let inner = manager.inner.lock().unwrap_or_else(|p| p.into_inner());
            (
                inner.enabled,
                inner.managed_by_env,
                state
                    .store
                    .sync_config()
                    .ok()
                    .and_then(|cfg| cfg.relay_pending_enabled),
                inner.bound_server_url.clone(),
                inner.bound_harness_id.clone(),
            )
        };
        let config = state.store.sync_config().unwrap_or_default();
        let enrollment = match (
            config.server_url.as_deref(),
            config.device_credential.as_deref(),
        ) {
            (Some(url), Some(credential)) => normalize_server_url(url)
                .ok()
                .map(|url| (url, credential.to_string())),
            _ => None,
        };
        if !desired {
            manager.cancel_current();
            manager.stop_listener(&state).await;
            state.set_relay_public_origin(None);
            let mut put_ok = true;
            if pending == Some(false) && enrollment.is_some() && !managed {
                let (server_url, credential) = enrollment.as_ref().unwrap();
                let epoch = manager
                    .server_info()
                    .map(|info| info.policy_epoch)
                    .unwrap_or(0);
                match put_relay_toggle(&state, server_url, credential, false, epoch).await {
                    Ok(info) => {
                        manager.set_server_info(info);
                        let _ = state.store.set_relay_pending(None);
                    }
                    Err(PutRelayError::Conflict) => {
                        let _ = crate::sync::run_sync_triggered(
                            &state,
                            crate::sync::SyncTrigger::RelayCoordinator,
                        )
                        .await;
                        put_ok = false;
                    }
                    Err(PutRelayError::Denied(_)) | Err(PutRelayError::Network) => {
                        put_ok = false;
                    }
                }
            }
            manager.set_state("disabled", None, false, None);
            let delay = if put_ok {
                None
            } else {
                attempt = attempt.saturating_add(1);
                Some(backoff_delay(attempt))
            };
            if let Some(delay) = delay {
                let retry_at = (chrono::Utc::now()
                    + chrono::Duration::milliseconds(delay.as_millis() as i64))
                .format("%Y-%m-%dT%H:%M:%SZ")
                .to_string();
                manager.set_retry_at(Some(retry_at));
                sleep_or_notify(&manager, &state, Some(delay)).await;
            } else {
                manager.set_retry_at(None);
                sleep_or_notify(&manager, &state, None).await;
            }
            continue;
        }
        // Enabled: enrollment + bound identity must match.
        if managed {
            // Admin env authorization: bind lazily to current enrollment.
            if bound_url.is_none() || bound_harness.is_none() {
                if let Some((url, _)) = &enrollment {
                    if let Ok(mut inner) = manager.inner.lock() {
                        inner.bound_server_url = Some(url.clone());
                        inner.bound_harness_id = Some(state.harness_id.clone());
                    }
                }
            }
        }
        let (bound_url, bound_harness) = {
            let inner = manager.inner.lock().unwrap_or_else(|p| p.into_inner());
            (
                inner.bound_server_url.clone(),
                inner.bound_harness_id.clone(),
            )
        };
        let bound_matches = match (&enrollment, &bound_url, &bound_harness) {
            (Some((url, _)), Some(bound), Some(harness)) => {
                bound == url && harness == &state.harness_id
            }
            _ => false,
        };
        if !bound_matches {
            manager.cancel_current();
            manager.stop_listener(&state).await;
            manager.set_state(
                "disabled",
                Some("enrollment_required".to_string()),
                false,
                None,
            );
            state.set_relay_public_origin(None);
            sleep_or_notify(&manager, &state, Some(Duration::from_secs(60))).await;
            continue;
        }
        let (server_url, device_credential) = enrollment.as_ref().unwrap();
        // Stale Server snapshots (e.g. remote_denied before Admin enabled the
        // master switch) must be refreshed before deciding to PUT or give up.
        if manager.server_info().is_none()
            || manager
                .server_info()
                .is_some_and(|info| !status_connectable(&info))
        {
            let _ =
                crate::sync::run_sync_triggered(&state, crate::sync::SyncTrigger::RelayCoordinator)
                    .await;
        }
        // Desktop UI toggle and Docker env both need an acknowledged PUT when
        // Server still has local_enabled=0. Previously only managed-by-env
        // retried, so a cleared pending flag left the node stuck.
        let effective_pending = if pending.is_none()
            && manager
                .server_info()
                .as_ref()
                .is_some_and(should_ack_local_enable)
        {
            Some(true)
        } else {
            pending
        };
        // Explicit toggle acknowledgement is required before any connection.
        if let Some(pending_value) = effective_pending {
            if !manager.server_info().is_some() {
                let _ = crate::sync::run_sync_triggered(
                    &state,
                    crate::sync::SyncTrigger::RelayCoordinator,
                )
                .await;
            }
            let epoch = manager
                .server_info()
                .map(|info| info.policy_epoch)
                .unwrap_or(0);
            match put_relay_toggle(&state, server_url, device_credential, pending_value, epoch)
                .await
            {
                Ok(info) => {
                    manager.set_server_info(info);
                    if pending.is_some() {
                        let _ = state.store.set_relay_pending(None);
                    }
                    attempt = 0;
                    manager.set_retry_at(None);
                    continue;
                }
                Err(PutRelayError::Conflict) => {
                    let _ = crate::sync::run_sync_triggered(
                        &state,
                        crate::sync::SyncTrigger::RelayCoordinator,
                    )
                    .await;
                    let matches = state
                        .store
                        .sync_config()
                        .ok()
                        .and_then(|cfg| cfg.relay_pending_enabled)
                        .map(|value| value == pending_value)
                        .unwrap_or(false);
                    if !matches {
                        continue;
                    }
                    attempt = attempt.saturating_add(1);
                    let delay = backoff_delay(attempt);
                    manager.set_state("connecting", Some("policy_conflict".into()), false, None);
                    let retry_at = (chrono::Utc::now()
                        + chrono::Duration::milliseconds(delay.as_millis() as i64))
                    .format("%Y-%m-%dT%H:%M:%SZ")
                    .to_string();
                    manager.set_retry_at(Some(retry_at));
                    sleep_or_notify(&manager, &state, Some(delay)).await;
                    continue;
                }
                Err(PutRelayError::Denied(code)) => {
                    manager.set_state("revoked", Some(code), false, None);
                    sleep_or_notify(&manager, &state, Some(Duration::from_secs(30))).await;
                    continue;
                }
                Err(PutRelayError::Network) => {
                    attempt = attempt.saturating_add(1);
                    let delay = backoff_delay(attempt);
                    manager.set_state("connecting", Some("sync_failed".into()), false, None);
                    let retry_at = (chrono::Utc::now()
                        + chrono::Duration::milliseconds(delay.as_millis() as i64))
                    .format("%Y-%m-%dT%H:%M:%SZ")
                    .to_string();
                    manager.set_retry_at(Some(retry_at));
                    sleep_or_notify(&manager, &state, Some(delay)).await;
                    continue;
                }
            }
        }
        // Refresh server authorization info before connecting if missing.
        if manager.server_info().is_none() {
            let _ =
                crate::sync::run_sync_triggered(&state, crate::sync::SyncTrigger::RelayCoordinator)
                    .await;
        }
        let server = manager.server_info();
        let allowed = match &server {
            Some(info) => {
                let protocol_ok = info.protocol.as_deref() == Some(PROTOCOL);
                let status_ok = matches!(info.status.as_str(), "offline" | "connecting" | "ready");
                if !protocol_ok {
                    manager.set_state(
                        "unsupported",
                        Some("unsupported_protocol".into()),
                        false,
                        None,
                    );
                    sleep_or_notify(&manager, &state, Some(Duration::from_secs(60))).await;
                    false
                } else if info.reason_code.as_deref() == Some("revoked") || info.status == "revoked"
                {
                    manager.cancel_current();
                    manager.stop_listener(&state).await;
                    manager.set_state("revoked", Some("revoked".into()), false, None);
                    state.set_relay_public_origin(None);
                    sleep_or_notify(&manager, &state, Some(Duration::from_secs(60))).await;
                    false
                } else if !status_ok {
                    if should_ack_local_enable(info) {
                        let _ = state.store.set_relay_pending(Some(true));
                        manager.set_state("connecting", Some("awaiting_ack".into()), false, None);
                        sleep_or_notify(&manager, &state, Some(Duration::from_secs(1))).await;
                        false
                    } else {
                        manager.cancel_current();
                        manager.stop_listener(&state).await;
                        let reason = info.reason_code.clone().unwrap_or_else(|| {
                            if info.status == "disabled" {
                                "awaiting_ack".to_string()
                            } else {
                                "remote_denied".to_string()
                            }
                        });
                        let status = if reason == "unsupported_protocol" {
                            "unsupported"
                        } else {
                            "disabled"
                        };
                        manager.set_state(status, Some(reason), false, None);
                        state.set_relay_public_origin(None);
                        sleep_or_notify(&manager, &state, Some(Duration::from_secs(30))).await;
                        false
                    }
                } else {
                    true
                }
            }
            None => {
                manager.set_state("offline", Some("sync_required".into()), false, None);
                sleep_or_notify(&manager, &state, Some(backoff_delay(attempt.max(1)))).await;
                false
            }
        };
        if !allowed {
            continue;
        }
        // Start the private listener and attempt one control session.
        let (port, token, listener_cancel) = match manager.start_listener(&state).await {
            Ok(value) => value,
            Err(_) => {
                manager.set_state("offline", Some("listener_failed".into()), false, None);
                attempt = attempt.saturating_add(1);
                let delay = backoff_delay(attempt);
                sleep_or_notify(&manager, &state, Some(delay)).await;
                continue;
            }
        };
        let cancel = CancellationToken::new();
        if let Ok(mut slot) = manager.current_cancel.lock() {
            *slot = Some(cancel.clone());
        }
        manager.set_state("connecting", None, true, None);
        // Listener remains alive while control is connected; on return we
        // tear down both so no endpoint stays routable without a session.
        let started = Instant::now();
        let exit = crate::relay::client::run_control_session(
            &state,
            &manager,
            server_url,
            device_credential,
            port,
            &token,
            cancel.clone(),
        )
        .await;
        tracing::warn!(
            reason = exit.reason_code.as_deref().unwrap_or("closed"),
            "relay control session ended"
        );
        listener_cancel.cancel();
        manager.stop_listener(&state).await;
        if let Ok(mut slot) = manager.current_cancel.lock() {
            *slot = None;
        }
        state.set_relay_public_origin(None);
        if state.shutdown.is_cancelled() {
            return;
        }
        let desired_now = manager
            .inner
            .lock()
            .map(|inner| inner.enabled)
            .unwrap_or(false);
        if !desired_now {
            continue;
        }
        if started.elapsed() >= Duration::from_secs(60) {
            attempt = 0;
        }
        match exit.reason_code.as_deref() {
            Some("revoked") => {
                manager.set_state("revoked", Some("revoked".into()), false, None);
                sleep_or_notify(&manager, &state, Some(Duration::from_secs(60))).await;
            }
            Some("remote_denied") | Some("user_banned") | Some("harness_banned") => {
                manager.set_state("disabled", Some("remote_denied".into()), false, None);
                sleep_or_notify(&manager, &state, Some(Duration::from_secs(60))).await;
            }
            Some("unsupported_protocol") => {
                manager.set_state(
                    "unsupported",
                    Some("unsupported_protocol".into()),
                    false,
                    None,
                );
                sleep_or_notify(&manager, &state, Some(Duration::from_secs(60))).await;
            }
            _ => {
                attempt = attempt.saturating_add(1);
                let delay = backoff_delay(attempt);
                let code = exit
                    .reason_code
                    .clone()
                    .unwrap_or_else(|| "offline".to_string());
                manager.set_state(
                    "offline",
                    Some(code),
                    true,
                    server.and_then(|info| info.public_origin),
                );
                let retry_at = (chrono::Utc::now()
                    + chrono::Duration::milliseconds(delay.as_millis() as i64))
                .format("%Y-%m-%dT%H:%M:%SZ")
                .to_string();
                manager.set_retry_at(Some(retry_at));
                sleep_or_notify(&manager, &state, Some(delay)).await;
            }
        }
    }
}

fn status_connectable(info: &ServerRelayInfo) -> bool {
    matches!(info.status.as_str(), "offline" | "connecting" | "ready")
}

/// True when this node has local intent enabled but Server has not yet
/// recorded `local_enabled` via PUT /v1/harness/relay.
fn should_ack_local_enable(info: &ServerRelayInfo) -> bool {
    if info.protocol.as_deref() != Some(PROTOCOL) {
        return false;
    }
    if info.status == "revoked" || info.reason_code.as_deref() == Some("revoked") {
        return false;
    }
    if info.local_enabled == Some(false) {
        return true;
    }
    info.status == "disabled" && info.local_enabled != Some(true) && info.reason_code.is_none()
}

/// Validate the Server-provided candidate node base against the locally
/// trusted node host: exact `https://<host>/n/<single-dns-label>`.
pub fn validate_public_origin(raw: &str) -> bool {
    parse_public_node_base(raw, &RelayManager::trusted_node_suffix()).is_some()
}

pub fn relay_status_json(view: &RelayStatusView) -> Value {
    serde_json::to_value(view).unwrap_or_else(|_| json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(status: &str, reason: Option<&str>, local_enabled: Option<bool>) -> ServerRelayInfo {
        ServerRelayInfo {
            protocol: Some(PROTOCOL.to_string()),
            status: status.to_string(),
            public_origin: None,
            policy_epoch: 6,
            reason_code: reason.map(str::to_string),
            local_enabled,
        }
    }

    #[test]
    fn desktop_retries_put_when_server_has_label_but_local_disabled() {
        assert!(should_ack_local_enable(&info(
            "disabled",
            None,
            Some(false)
        )));
        assert!(should_ack_local_enable(&info(
            "disabled",
            Some("remote_denied"),
            Some(false)
        )));
        assert!(should_ack_local_enable(&info("disabled", None, None)));
        assert!(!should_ack_local_enable(&info(
            "disabled",
            None,
            Some(true)
        )));
        assert!(!should_ack_local_enable(&info(
            "disabled",
            Some("remote_denied"),
            Some(true)
        )));
        assert!(!should_ack_local_enable(&info("offline", None, Some(true))));
        assert!(!should_ack_local_enable(&info(
            "revoked",
            Some("revoked"),
            Some(true)
        )));
    }

    #[test]
    fn validate_public_origin_accepts_only_path_based_node_base() {
        let host = RelayManager::trusted_node_suffix();
        assert!(validate_public_origin(&format!(
            "https://{host}/n/xgrass-abc"
        )));
        assert!(validate_public_origin(&format!(
            "https://{host}/n/xgrass-abc/"
        )));
        for bad in [
            format!("https://xgrass-abc.{host}"),
            format!("https://{host}"),
            format!("https://{host}/"),
            format!("https://{host}/n/xgrass-abc/api"),
            format!("https://{host}/n/../x"),
            format!("http://{host}/n/xgrass-abc"),
            format!("https://{host}:8443/n/xgrass-abc"),
            format!("https://user:pass@{host}/n/xgrass-abc"),
            format!("https://{host}?x=1/n/xgrass-abc"),
            format!("https://{host}.evil.com/n/xgrass-abc"),
            format!("https://{host}/n/a.b"),
            format!("https://{host}/n/-bad"),
            format!("https://{host}/n/Bad"),
            format!("https://{host}/n/"),
            "https://nodes.example.com/n/xgrass-abc".to_string(),
        ] {
            assert!(!validate_public_origin(&bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn relay_ready_and_offline_transitions_wake_sync_notify() {
        let manager = RelayManager::new();
        let notify = Arc::new(Notify::new());
        manager.bind_sync_notify(notify.clone());
        manager.mark_connected(Some("https://chat-nodes.example.com/n/test".to_string()));
        assert!(
            tokio::time::timeout(Duration::from_millis(100), notify.notified())
                .await
                .is_ok(),
            "ready must wake sync"
        );
        manager.set_state("offline", None, false, None);
        assert!(
            tokio::time::timeout(Duration::from_millis(100), notify.notified())
                .await
                .is_ok(),
            "leaving ready must wake sync"
        );
        manager.set_state("offline", None, false, None);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), notify.notified())
                .await
                .is_err(),
            "non-transition must not wake sync"
        );
    }
}
