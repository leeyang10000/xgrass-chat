//! Optional mobile push fan-out for authenticated harness notifications.
//!
//! The Server never stores Google credentials or private keys. FCM HTTP v1 is
//! disabled by default and only enabled when runtime environment credentials
//! (`XGRASS_FCM_PROJECT_ID` plus `XGRASS_FCM_ACCESS_TOKEN` or
//! `XGRASS_FCM_ACCESS_TOKEN_FILE`) are present. When disabled, notifications
//! are still accepted and recorded; only remote push delivery is skipped.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub const PUSH_SEND_TIMEOUT: Duration = Duration::from_secs(5);
pub const PUSH_CONCURRENCY: usize = 8;
pub const MAX_PUSH_RECIPIENTS: usize = 200;

/// Closed set of notification kinds accepted from harness nodes. No chat
/// content, titles, commands, attachments or keys travel on this protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotifyKind {
    ChatDone,
    ScheduleReminder,
    ApprovalAsk,
}

impl NotifyKind {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "chat_done" => Some(Self::ChatDone),
            "schedule_reminder" => Some(Self::ScheduleReminder),
            "approval_ask" => Some(Self::ApprovalAsk),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ChatDone => "chat_done",
            Self::ScheduleReminder => "schedule_reminder",
            Self::ApprovalAsk => "approval_ask",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PushMessage<'a> {
    pub kind: NotifyKind,
    pub harness_id: &'a str,
    pub event_id: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushResult {
    Delivered,
    Disabled,
    /// The provider permanently rejected this device token (for example FCM
    /// `404`/`UNREGISTERED`); callers may remove the stored registration.
    InvalidToken,
    Failed(String),
}

/// Replaceable push transport. Implementations must bound their own network
/// timeouts and must never block chat handling.
pub trait PushSender: Send + Sync {
    fn enabled(&self) -> bool;
    fn send<'a>(
        &'a self,
        platform: &'a str,
        token: &'a str,
        message: PushMessage<'a>,
    ) -> BoxFuture<'a, PushResult>;
}

/// Default sender when no FCM credentials are configured.
#[derive(Debug, Default)]
pub struct DisabledPushSender;

impl PushSender for DisabledPushSender {
    fn enabled(&self) -> bool {
        false
    }

    fn send<'a>(
        &'a self,
        _platform: &'a str,
        _token: &'a str,
        _message: PushMessage<'a>,
    ) -> BoxFuture<'a, PushResult> {
        Box::pin(async { PushResult::Disabled })
    }
}

/// Resolve the OAuth access token before each FCM request so short-lived
/// credentials rotated on disk or in the process environment keep working
/// without restarting the Server.
#[derive(Debug, Clone)]
pub enum FcmTokenSource {
    Static(String),
    File(PathBuf),
    EnvVar(String),
}

impl FcmTokenSource {
    pub fn resolve(&self) -> Result<String, String> {
        let value = match self {
            Self::Static(token) => token.clone(),
            Self::File(path) => std::fs::read_to_string(path)
                .map_err(|error| format!("read FCM access token file failed: {error}"))?,
            Self::EnvVar(name) => {
                std::env::var(name).map_err(|_| format!("FCM access token env {name} is missing"))?
            }
        };
        let token = value.trim().to_string();
        if token.is_empty() {
            return Err("FCM access token is empty".into());
        }
        Ok(token)
    }
}

/// FCM HTTP v1 sender. The OAuth access token is supplied through the runtime
/// environment (or a mounted secret file); it is never persisted in MySQL and
/// is re-read for every send when backed by a rotatable source.
pub struct FcmPushSender {
    client: reqwest::Client,
    endpoint: String,
    token_source: FcmTokenSource,
}

impl FcmPushSender {
    pub fn new(project_id: &str, access_token: &str) -> Result<Self, String> {
        let project_id = project_id.trim();
        if project_id.is_empty() {
            return Err("FCM project id is required".into());
        }
        let endpoint = format!("https://fcm.googleapis.com/v1/projects/{project_id}/messages:send");
        Self::with_endpoint(endpoint, access_token)
    }

    pub fn with_endpoint(endpoint: String, access_token: &str) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .timeout(PUSH_SEND_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| format!("build FCM HTTP client failed: {error}"))?;
        Self::with_client(client, endpoint, access_token)
    }

    pub(crate) fn with_client(
        client: reqwest::Client,
        endpoint: String,
        access_token: &str,
    ) -> Result<Self, String> {
        let access_token = access_token.trim();
        if access_token.is_empty() {
            return Err("FCM access token is required".into());
        }
        Self::with_client_and_source(
            client,
            endpoint,
            FcmTokenSource::Static(access_token.to_string()),
        )
    }

    pub(crate) fn with_client_and_source(
        client: reqwest::Client,
        endpoint: String,
        token_source: FcmTokenSource,
    ) -> Result<Self, String> {
        let endpoint = endpoint.trim();
        if endpoint.is_empty() {
            return Err("FCM endpoint is required".into());
        }
        Ok(Self {
            client,
            endpoint: endpoint.to_string(),
            token_source,
        })
    }

    pub fn with_endpoint_and_source(
        endpoint: String,
        project_id: Option<&str>,
        token_source: FcmTokenSource,
    ) -> Result<Self, String> {
        let endpoint = match endpoint.trim() {
            "" => match project_id.map(str::trim).filter(|value| !value.is_empty()) {
                Some(project_id) => {
                    format!("https://fcm.googleapis.com/v1/projects/{project_id}/messages:send")
                }
                None => return Err("FCM project id or endpoint is required".into()),
            },
            endpoint => endpoint.to_string(),
        };
        let client = reqwest::Client::builder()
            .timeout(PUSH_SEND_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| format!("build FCM HTTP client failed: {error}"))?;
        Self::with_client_and_source(client, endpoint, token_source)
    }

    /// Choose the rotatable token source from runtime configuration. An
    /// explicit token file takes precedence because it is the credential that
    /// orchestration rotates; an inline token remains the static fallback.
    pub fn token_source_from_parts(
        access_token: Option<&str>,
        access_token_file: Option<&str>,
    ) -> Option<FcmTokenSource> {
        if let Some(path) = access_token_file
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            return Some(FcmTokenSource::File(PathBuf::from(path)));
        }
        access_token
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|token| FcmTokenSource::Static(token.to_string()))
    }

    pub fn from_env() -> Option<Self> {
        let project_id = std::env::var("XGRASS_FCM_PROJECT_ID").ok();
        let access_token = std::env::var("XGRASS_FCM_ACCESS_TOKEN").ok();
        let access_token_file = std::env::var("XGRASS_FCM_ACCESS_TOKEN_FILE").ok();
        let endpoint = std::env::var("XGRASS_FCM_ENDPOINT").ok();
        let source = Self::token_source_from_parts(
            access_token.as_deref(),
            access_token_file.as_deref(),
        )?;
        let endpoint = endpoint.as_deref().map(str::trim).filter(|v| !v.is_empty());
        let project = project_id
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty());
        Self::with_endpoint_and_source(
            endpoint.unwrap_or_default().to_string(),
            project,
            source,
        )
        .ok()
    }
}

impl PushSender for FcmPushSender {
    fn enabled(&self) -> bool {
        true
    }

    fn send<'a>(
        &'a self,
        platform: &'a str,
        token: &'a str,
        message: PushMessage<'a>,
    ) -> BoxFuture<'a, PushResult> {
        Box::pin(async move {
            // FCM HTTP v1 requires every `data` value to be a string. Only the
            // fixed event envelope is sent; the phone renders local copy.
            // Android receives a data-only message (single responsibility:
            // local notification). iOS receives APNs localized alert keys in
            // `apns.payload.aps.alert` (not the cross-platform generic
            // `message.notification`) plus the same closed data envelope so
            // the system can display it even when the app is suspended; the
            // app treats that ID as already displayed and never posts a
            // duplicate local notification.
            let resolved_token = match self.token_source.resolve() {
                Ok(token) => token,
                Err(error) => return PushResult::Failed(error),
            };
            let envelope = json!({
                "kind": message.kind.as_str(),
                "harness_id": message.harness_id,
                "event_id": message.event_id,
            });
            let payload = if platform.eq_ignore_ascii_case("ios") {
                let body_loc_key = match message.kind {
                    NotifyKind::ChatDone => "XGRASS_CHAT_DONE",
                    NotifyKind::ScheduleReminder => "XGRASS_REMINDER_DUE",
                    NotifyKind::ApprovalAsk => "XGRASS_APPROVAL_WAITING",
                };
                json!({
                    "message": {
                        "token": token,
                        "data": envelope,
                        "apns": {
                            "headers": {
                                "apns-push-type": "alert",
                                "apns-priority": "10",
                            },
                            "payload": {
                                "aps": {
                                    "alert": {
                                        "title-loc-key": "XGRASS_CHAT_TITLE",
                                        "loc-key": body_loc_key,
                                    },
                                    "sound": "default"
                                }
                            }
                        }
                    }
                })
            } else {
                json!({
                    "message": {
                        "token": token,
                        "data": envelope
                    }
                })
            };
            let response = match self
                .client
                .post(&self.endpoint)
                .bearer_auth(&resolved_token)
                .json(&payload)
                .send()
                .await
            {
                Ok(response) => response,
                Err(error) => return PushResult::Failed(format!("FCM request failed: {error}")),
            };
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            if status.is_success() {
                return PushResult::Delivered;
            }
            if status.as_u16() == 404 || status.as_u16() == 400 && text.contains("UNREGISTERED") {
                return PushResult::InvalidToken;
            }
            if text.contains("UNREGISTERED") {
                return PushResult::InvalidToken;
            }
            let snippet: String = text.chars().take(200).collect();
            PushResult::Failed(format!("FCM HTTP {}: {snippet}", status.as_u16()))
        })
    }
}

/// Build the sender from already-read runtime values (kept pure for tests).
pub fn sender_from_parts(
    project_id: Option<&str>,
    access_token: Option<&str>,
    endpoint: Option<&str>,
) -> Arc<dyn PushSender> {
    let token = access_token
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let project = project_id.map(str::trim).filter(|value| !value.is_empty());
    let endpoint = endpoint.map(str::trim).filter(|value| !value.is_empty());
    if let Some(token) = token {
        let sender = match (endpoint, project) {
            (Some(endpoint), _) => FcmPushSender::with_endpoint(endpoint.to_string(), token),
            (None, Some(project)) => FcmPushSender::new(project, token),
            (None, None) => Err("FCM project id is required".into()),
        };
        if let Ok(sender) = sender {
            return Arc::new(sender);
        }
    }
    Arc::new(DisabledPushSender)
}

/// Sender configured from the Server runtime environment; disabled by default.
pub fn sender_from_env() -> Arc<dyn PushSender> {
    match FcmPushSender::from_env() {
        Some(sender) => Arc::new(sender),
        None => Arc::new(DisabledPushSender),
    }
}

/// One authorized device to consider for a notification fan-out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanoutRecipient {
    /// Internal device row id (used for invalid-token cleanup).
    pub device_id: String,
    /// Registered device platform: `android` or `ios`.
    pub platform: String,
    pub provider: String,
    pub token: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FanoutOutcome {
    pub recipients: usize,
    pub pushed: usize,
    pub failed: usize,
    pub invalid_device_ids: Vec<String>,
}

enum PerRecipient {
    Delivered,
    Failed,
    Invalid(String),
}

/// Push to FCM recipients with bounded concurrency and per-send timeout.
/// Provider `none` devices still count as recipients (they rely on local/SSE
/// notifications) but never trigger a network call. Failures are counted and
/// never fail the overall notification.
pub async fn fanout_push(
    sender: &dyn PushSender,
    recipients: &[FanoutRecipient],
    kind: NotifyKind,
    harness_id: &str,
    event_id: &str,
    timeout: Duration,
) -> FanoutOutcome {
    let mut outcome = FanoutOutcome {
        recipients: recipients.len(),
        ..Default::default()
    };
    if recipients.is_empty() || !sender.enabled() {
        return outcome;
    }
    use futures::StreamExt as _;
    let futures = recipients
        .iter()
        .take(MAX_PUSH_RECIPIENTS)
        .filter(|recipient| recipient.provider == "fcm" && recipient.token.is_some())
        .map(|recipient| {
            let device_id = recipient.device_id.clone();
            let platform = recipient.platform.as_str();
            let token = recipient.token.as_deref().unwrap_or("");
            async move {
                let message = PushMessage {
                    kind,
                    harness_id,
                    event_id,
                };
                match tokio::time::timeout(timeout, sender.send(platform, token, message)).await {
                    Ok(PushResult::Delivered) => PerRecipient::Delivered,
                    Ok(PushResult::InvalidToken) => PerRecipient::Invalid(device_id),
                    Ok(PushResult::Failed(error)) => {
                        tracing::warn!(
                            device_id = %device_id,
                            "push delivery failed: {error}"
                        );
                        PerRecipient::Failed
                    }
                    Ok(PushResult::Disabled) | Err(_) => PerRecipient::Failed,
                }
            }
        })
        .collect::<Vec<_>>();
    let results: Vec<PerRecipient> = futures::stream::iter(futures)
        .buffer_unordered(PUSH_CONCURRENCY)
        .collect()
        .await;
    for result in results {
        match result {
            PerRecipient::Delivered => outcome.pushed += 1,
            PerRecipient::Failed => outcome.failed += 1,
            PerRecipient::Invalid(device_id) => {
                outcome.invalid_device_ids.push(device_id);
            }
        }
    }
    outcome.invalid_device_ids.sort();
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    use axum::extract::{Path, State};
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::post;
    use axum::{Json, Router};
    use serde_json::Value;

    struct MockSender {
        result: PushResult,
        delay: Duration,
        calls: AtomicUsize,
    }

    impl MockSender {
        fn new(result: PushResult) -> Self {
            Self {
                result,
                delay: Duration::ZERO,
                calls: AtomicUsize::new(0),
            }
        }

        fn slow(result: PushResult, delay: Duration) -> Self {
            Self {
                result,
                delay,
                calls: AtomicUsize::new(0),
            }
        }
    }

    impl PushSender for MockSender {
        fn enabled(&self) -> bool {
            true
        }

        fn send<'a>(
            &'a self,
            _platform: &'a str,
            _token: &'a str,
            _message: PushMessage<'a>,
        ) -> BoxFuture<'a, PushResult> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                if !self.delay.is_zero() {
                    tokio::time::sleep(self.delay).await;
                }
                self.result.clone()
            })
        }
    }

    fn recipient(id: &str, provider: &str, token: Option<&str>) -> FanoutRecipient {
        recipient_on("android", id, provider, token)
    }

    fn recipient_on(
        platform: &str,
        id: &str,
        provider: &str,
        token: Option<&str>,
    ) -> FanoutRecipient {
        FanoutRecipient {
            device_id: id.to_string(),
            platform: platform.to_string(),
            provider: provider.to_string(),
            token: token.map(str::to_string),
        }
    }

    #[test]
    fn notify_kind_wire_strings_are_closed() {
        assert_eq!(NotifyKind::parse("chat_done"), Some(NotifyKind::ChatDone));
        assert_eq!(
            NotifyKind::parse("schedule_reminder"),
            Some(NotifyKind::ScheduleReminder)
        );
        assert_eq!(
            NotifyKind::parse("approval_ask"),
            Some(NotifyKind::ApprovalAsk)
        );
        assert_eq!(NotifyKind::parse("chat"), None);
        assert_eq!(NotifyKind::parse(""), None);
        assert_eq!(NotifyKind::ChatDone.as_str(), "chat_done");
    }

    #[test]
    fn push_sender_is_disabled_by_default_without_credentials() {
        assert!(!sender_from_parts(None, None, None).enabled());
        assert!(!sender_from_parts(Some(""), Some("  "), None).enabled());
        assert!(!sender_from_parts(Some("proj"), None, None).enabled());
        // A project id alone (no access token) stays disabled.
        assert!(!sender_from_parts(Some("proj"), None, None).enabled());
        assert!(sender_from_parts(Some("proj"), Some("token"), None).enabled());
        let disabled = DisabledPushSender;
        assert!(!disabled.enabled());
    }

    #[tokio::test]
    async fn disabled_sender_counts_recipients_but_pushes_nothing() {
        let sender = DisabledPushSender;
        let outcome = fanout_push(
            &sender,
            &[
                recipient("d1", "fcm", Some("token-1")),
                recipient("d2", "none", None),
            ],
            NotifyKind::ChatDone,
            "h_node",
            "evt-1",
            Duration::from_millis(50),
        )
        .await;
        assert_eq!(
            outcome,
            FanoutOutcome {
                recipients: 2,
                pushed: 0,
                failed: 0,
                invalid_device_ids: Vec::new(),
            }
        );
    }

    #[tokio::test]
    async fn fanout_counts_delivery_failure_and_invalid_tokens_independently() {
        let delivered = MockSender::new(PushResult::Delivered);
        let outcome = fanout_push(
            &delivered,
            &[
                recipient("d1", "fcm", Some("token-1")),
                recipient("d2", "none", None),
            ],
            NotifyKind::ScheduleReminder,
            "h_node",
            "evt-2",
            Duration::from_millis(100),
        )
        .await;
        assert_eq!(outcome.recipients, 2);
        assert_eq!(outcome.pushed, 1);
        assert_eq!(outcome.failed, 0);
        assert_eq!(delivered.calls.load(Ordering::SeqCst), 1);

        let failing = MockSender::new(PushResult::Failed("HTTP 500".into()));
        let outcome = fanout_push(
            &failing,
            &[recipient("d1", "fcm", Some("token-1"))],
            NotifyKind::ApprovalAsk,
            "h_node",
            "evt-3",
            Duration::from_millis(100),
        )
        .await;
        assert_eq!(outcome.recipients, 1);
        assert_eq!(outcome.pushed, 0);
        assert_eq!(outcome.failed, 1);

        let invalid = MockSender::new(PushResult::InvalidToken);
        let outcome = fanout_push(
            &invalid,
            &[
                recipient("d2", "fcm", Some("token-2")),
                recipient("d1", "fcm", Some("token-1")),
            ],
            NotifyKind::ChatDone,
            "h_node",
            "evt-4",
            Duration::from_millis(100),
        )
        .await;
        assert_eq!(outcome.pushed, 0);
        assert_eq!(outcome.failed, 0);
        assert_eq!(outcome.invalid_device_ids, vec!["d1", "d2"]);
    }

    #[tokio::test]
    async fn slow_sender_is_bounded_by_timeout_and_does_not_hang_fanout() {
        let slow = MockSender::slow(PushResult::Delivered, Duration::from_millis(500));
        let started = Instant::now();
        let outcome = fanout_push(
            &slow,
            &[recipient("d1", "fcm", Some("token-1"))],
            NotifyKind::ChatDone,
            "h_node",
            "evt-timeout",
            Duration::from_millis(20),
        )
        .await;
        assert!(started.elapsed() < Duration::from_millis(400));
        assert_eq!(outcome.recipients, 1);
        assert_eq!(outcome.pushed, 0);
        assert_eq!(outcome.failed, 1);
    }

    struct MockFcmState {
        captured: Mutex<Option<(String, Option<String>, Value)>>,
    }

    async fn spawn_fcm_mock(
        status: StatusCode,
        body: &'static str,
        delay: Duration,
    ) -> (String, Arc<MockFcmState>, tokio::task::JoinHandle<()>) {
        let state = Arc::new(MockFcmState {
            captured: Mutex::new(None),
        });
        let router = Router::new()
            .route(
                "/{*path}",
                post(
                    move |State(state): State<Arc<MockFcmState>>,
                          Path(path): Path<String>,
                          headers: HeaderMap,
                          Json(payload): Json<Value>| async move {
                        if !delay.is_zero() {
                            tokio::time::sleep(delay).await;
                        }
                        let auth = headers
                            .get("authorization")
                            .and_then(|value| value.to_str().ok())
                            .map(str::to_string);
                        *state.captured.lock().unwrap() = Some((format!("/{path}"), auth, payload));
                        (status, body)
                    },
                ),
            )
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        (format!("http://{addr}"), state, task)
    }

    fn test_client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
    }

    #[tokio::test]
    async fn fcm_sender_posts_v1_data_only_message_and_classifies_responses() {
        let (base, state, task) = spawn_fcm_mock(StatusCode::OK, "{}", Duration::ZERO).await;
        let sender = FcmPushSender::with_client(
            test_client(),
            format!("{base}/v1/projects/proj/messages:send"),
            "test-access-token",
        )
        .unwrap();
        let result = sender
            .send(
                "android",
                "device-token-1",
                PushMessage {
                    kind: NotifyKind::ApprovalAsk,
                    harness_id: "h_node_1",
                    event_id: "req_123",
                },
            )
            .await;
        assert_eq!(result, PushResult::Delivered);
        let (path, auth, payload) = state.captured.lock().unwrap().clone().unwrap();
        assert_eq!(path, "/v1/projects/proj/messages:send");
        assert_eq!(auth.as_deref(), Some("Bearer test-access-token"));
        assert_eq!(
            payload,
            json!({
                "message": {
                    "token": "device-token-1",
                    "data": {
                        "kind": "approval_ask",
                        "harness_id": "h_node_1",
                        "event_id": "req_123",
                    }
                }
            })
        );
        let data = payload["message"]["data"].as_object().unwrap();
        assert_eq!(data.len(), 3, "notify payload carries no chat content");
        task.abort();

        // iOS via FCM/APNs uses localized alert keys inside the APNs payload
        // (not the generic cross-platform notification block) with the same
        // closed data envelope, never chat content.
        let (base, state, task) = spawn_fcm_mock(StatusCode::OK, "{}", Duration::ZERO).await;
        let sender = FcmPushSender::with_client(
            test_client(),
            format!("{base}/v1/projects/proj/messages:send"),
            "test-access-token",
        )
        .unwrap();
        let result = sender
            .send(
                "ios",
                "apns-device-token",
                PushMessage {
                    kind: NotifyKind::ScheduleReminder,
                    harness_id: "h_node_1",
                    event_id: "evt_ios_1",
                },
            )
            .await;
        assert_eq!(result, PushResult::Delivered);
        let (_, _, payload) = state.captured.lock().unwrap().clone().unwrap();
        assert_eq!(
            payload["message"]["data"],
            json!({
                "kind": "schedule_reminder",
                "harness_id": "h_node_1",
                "event_id": "evt_ios_1",
            })
        );
        assert!(
            payload["message"].get("notification").is_none(),
            "iOS must use apns.payload.aps.alert, not generic notification"
        );
        assert_eq!(
            payload["message"]["apns"]["payload"]["aps"]["alert"]["title-loc-key"],
            "XGRASS_CHAT_TITLE"
        );
        assert_eq!(
            payload["message"]["apns"]["payload"]["aps"]["alert"]["loc-key"],
            "XGRASS_REMINDER_DUE"
        );
        assert_eq!(
            payload["message"]["apns"]["payload"]["aps"]["sound"],
            "default"
        );
        assert_eq!(
            payload["message"]["apns"]["headers"]["apns-push-type"],
            "alert"
        );
        assert!(payload["message"].get("android").is_none());
        assert_eq!(
            payload["message"]["data"].as_object().unwrap().len(),
            3,
            "iOS notify payload carries only the closed event envelope"
        );
        task.abort();

        let (base, _state, task) =
            spawn_fcm_mock(StatusCode::NOT_FOUND, "{}", Duration::ZERO).await;
        let sender =
            FcmPushSender::with_client(test_client(), format!("{base}/send"), "token").unwrap();
        assert_eq!(
            sender
                .send(
                    "android",
                    "bad",
                    PushMessage {
                        kind: NotifyKind::ChatDone,
                        harness_id: "h",
                        event_id: "e",
                    }
                )
                .await,
            PushResult::InvalidToken
        );
        task.abort();

        let (base, _state, task) = spawn_fcm_mock(
            StatusCode::BAD_REQUEST,
            r#"{"error":{"details":[{"errorCode":"UNREGISTERED"}]}}"#,
            Duration::ZERO,
        )
        .await;
        let sender =
            FcmPushSender::with_client(test_client(), format!("{base}/send"), "token").unwrap();
        assert_eq!(
            sender
                .send(
                    "android",
                    "bad",
                    PushMessage {
                        kind: NotifyKind::ChatDone,
                        harness_id: "h",
                        event_id: "e",
                    }
                )
                .await,
            PushResult::InvalidToken
        );
        task.abort();

        let (base, _state, task) =
            spawn_fcm_mock(StatusCode::INTERNAL_SERVER_ERROR, "boom", Duration::ZERO).await;
        let sender =
            FcmPushSender::with_client(test_client(), format!("{base}/send"), "token").unwrap();
        match sender
            .send(
                "android",
                "token",
                PushMessage {
                    kind: NotifyKind::ChatDone,
                    harness_id: "h",
                    event_id: "e",
                },
            )
            .await
        {
            PushResult::Failed(message) => assert!(message.contains("500")),
            other => panic!("expected failure, got {other:?}"),
        }
        task.abort();
    }

    #[tokio::test]
    async fn fcm_sender_rereads_rotated_access_token_file_per_send() {
        let dir = tempfile::tempdir().unwrap();
        let token_path = dir.path().join("fcm-token");
        std::fs::write(&token_path, "token-generation-1\n").unwrap();
        let (base, state, task) = spawn_fcm_mock(StatusCode::OK, "{}", Duration::ZERO).await;
        let source = FcmTokenSource::File(token_path.clone());
        let sender = FcmPushSender::with_client_and_source(
            test_client(),
            format!("{base}/send"),
            source.clone(),
        )
        .unwrap();
        let message = || PushMessage {
            kind: NotifyKind::ChatDone,
            harness_id: "h",
            event_id: "e",
        };
        assert_eq!(
            sender.send("android", "device", message()).await,
            PushResult::Delivered
        );
        assert_eq!(
            state.captured.lock().unwrap().clone().unwrap().1.as_deref(),
            Some("Bearer token-generation-1")
        );

        // The rotated secret is picked up without rebuilding the sender.
        std::fs::write(&token_path, "token-generation-2\n").unwrap();
        assert_eq!(
            sender.send("ios", "device", message()).await,
            PushResult::Delivered
        );
        assert_eq!(
            state.captured.lock().unwrap().clone().unwrap().1.as_deref(),
            Some("Bearer token-generation-2")
        );

        // An empty/missing rotated file fails the send instead of reusing a
        // stale token.
        std::fs::write(&token_path, "  \n").unwrap();
        match sender.send("android", "device", message()).await {
            PushResult::Failed(error) => assert!(error.contains("empty")),
            other => panic!("expected failure, got {other:?}"),
        }
        std::fs::remove_file(&token_path).unwrap();
        match sender.send("android", "device", message()).await {
            PushResult::Failed(error) => assert!(error.contains("read FCM access token file")),
            other => panic!("expected failure, got {other:?}"),
        }
        task.abort();

        // File source takes precedence over a static inline token when both
        // are configured, so rotated files are never shadowed by startup env.
        let source = FcmPushSender::token_source_from_parts(Some("inline"), Some("/tmp/x")).unwrap();
        assert!(matches!(source, FcmTokenSource::File(_)));
        let source = FcmPushSender::token_source_from_parts(Some("inline"), None).unwrap();
        assert!(matches!(source, FcmTokenSource::Static(ref t) if t == "inline"));
    }
}
