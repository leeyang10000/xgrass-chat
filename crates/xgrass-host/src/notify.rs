//! Best-effort, bounded outbound notifications from a node to the Server.
//!
//! Nothing is sent unless this node is enrolled with a stored `xgd_` device
//! credential AND `XGRASS_SERVER_URL` is set to the same server. Notifications
//! only carry `{kind, harness_id, event_id}`; no chat content, title, command,
//! attachment or key ever leaves through this path. Failures are logged and
//! never block chat or the local SSE stream.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use xgrass_core::ChatEvent;

use crate::keys::NodeSyncConfig;
use crate::state::HostState;
use crate::sync::normalize_server_url;

pub const NOTIFY_TIMEOUT: Duration = Duration::from_secs(5);
pub const NOTIFY_QUEUE_CAPACITY: usize = 64;
pub const MAX_NOTIFY_EVENT_ID_LEN: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifyKind {
    ChatDone,
    ScheduleReminder,
    ApprovalAsk,
}

impl NotifyKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ChatDone => "chat_done",
            Self::ScheduleReminder => "schedule_reminder",
            Self::ApprovalAsk => "approval_ask",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifyPayload {
    pub kind: String,
    pub harness_id: String,
    pub event_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotifyJob {
    pub kind: NotifyKind,
    pub event_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotifyTarget {
    pub server_url: String,
    pub device_credential: String,
}

fn valid_event_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_NOTIFY_EVENT_ID_LEN
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
}

fn fallback_event_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn safe_event_id(raw: String) -> String {
    if valid_event_id(&raw) {
        raw
    } else {
        fallback_event_id()
    }
}

/// Map a chat event to the closed notify protocol. Only `done`,
/// `schedule-trigger` and `approval-ask` produce notifications.
pub fn notify_job_for_event(event: &ChatEvent) -> Option<NotifyJob> {
    match event {
        ChatEvent::Done { .. } => Some(NotifyJob {
            kind: NotifyKind::ChatDone,
            event_id: fallback_event_id(),
        }),
        ChatEvent::ScheduleTrigger {
            schedule,
            occurrence_at,
        } => {
            let schedule_id = schedule
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty());
            let raw = match schedule_id {
                Some(id) => format!("{id}:{occurrence_at}"),
                None => format!("occurrence:{occurrence_at}"),
            };
            Some(NotifyJob {
                kind: NotifyKind::ScheduleReminder,
                event_id: safe_event_id(raw),
            })
        }
        ChatEvent::ApprovalAsk { request_id, .. } => Some(NotifyJob {
            kind: NotifyKind::ApprovalAsk,
            event_id: safe_event_id(request_id.clone()),
        }),
        _ => None,
    }
}

/// Resolve whether notifications are configured. Requires the explicit
/// `XGRASS_SERVER_URL` environment value to match the enrolled server and a
/// stored `xgd_` device credential.
pub fn notify_target_from(env_url: Option<&str>, config: &NodeSyncConfig) -> Option<NotifyTarget> {
    let raw = env_url?.trim();
    if raw.is_empty() {
        return None;
    }
    let env = normalize_server_url(raw).ok()?;
    let stored_raw = config.server_url.as_deref()?;
    let stored = normalize_server_url(stored_raw).ok()?;
    if env != stored {
        return None;
    }
    let credential = config.device_credential.as_deref()?.trim();
    if credential.is_empty() || !credential.starts_with("xgd_") {
        return None;
    }
    Some(NotifyTarget {
        server_url: stored,
        device_credential: credential.to_string(),
    })
}

/// POST one notification with a hard timeout. Any non-2xx response is an
/// error that the worker only logs.
pub async fn send_notify(
    client: &reqwest::Client,
    target: &NotifyTarget,
    payload: &NotifyPayload,
    timeout: Duration,
) -> Result<u16, String> {
    let future = async {
        let response = client
            .post(format!("{}/v1/harness/notify", target.server_url))
            .bearer_auth(&target.device_credential)
            .json(payload)
            .send()
            .await
            .map_err(|error| format!("notify request failed: {error}"))?;
        let status = response.status();
        if status.is_success() {
            return Ok(status.as_u16());
        }
        let text = response.text().await.unwrap_or_default();
        let snippet: String = text.chars().take(200).collect();
        Err(format!("notify rejected ({}): {snippet}", status.as_u16()))
    };
    tokio::time::timeout(timeout, future)
        .await
        .map_err(|_| "notify request timed out".to_string())?
}

/// Send only when a target is configured. Unconfigured nodes make no request.
pub async fn maybe_send_notify(
    client: &reqwest::Client,
    target: Option<&NotifyTarget>,
    payload: &NotifyPayload,
    timeout: Duration,
) -> Result<Option<u16>, String> {
    let Some(target) = target else {
        return Ok(None);
    };
    send_notify(client, target, payload, timeout)
        .await
        .map(Some)
}

fn configured_target(state: &HostState) -> Option<NotifyTarget> {
    let env_url = std::env::var("XGRASS_SERVER_URL").ok();
    let config = state.store.sync_config().ok()?;
    notify_target_from(env_url.as_deref(), &config)
}

/// Spawn the event collector and the bounded async notification worker.
pub fn spawn_notify_loop(state: HostState) {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<NotifyJob>(NOTIFY_QUEUE_CAPACITY);
    let subscription_state = state.clone();
    tokio::spawn(async move {
        let mut events = subscription_state.service.subscribe();
        loop {
            tokio::select! {
                _ = subscription_state.shutdown.cancelled() => break,
                result = events.recv() => {
                    match result {
                        Ok(event) => {
                            if let Some(job) = notify_job_for_event(&event) {
                                match tx.try_send(job) {
                                    Ok(()) => {}
                                    Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                                        tracing::warn!("harness notify queue full; dropping event");
                                    }
                                    Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => break,
                                }
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    });
    tokio::spawn(async move {
        let client = match reqwest::Client::builder()
            .timeout(NOTIFY_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
        {
            Ok(client) => client,
            Err(error) => {
                tracing::warn!("harness notify disabled: cannot build HTTP client: {error}");
                return;
            }
        };
        loop {
            tokio::select! {
                _ = state.shutdown.cancelled() => break,
                job = rx.recv() => {
                    let Some(job) = job else { break };
                    let target = configured_target(&state);
                    let payload = NotifyPayload {
                        kind: job.kind.as_str().to_string(),
                        harness_id: state.harness_id.clone(),
                        event_id: job.event_id,
                    };
                    match maybe_send_notify(
                        &client,
                        target.as_ref(),
                        &payload,
                        NOTIFY_TIMEOUT,
                    )
                    .await
                    {
                        Ok(Some(status)) => {
                            tracing::debug!(status, kind = %payload.kind, "harness notify delivered");
                        }
                        Ok(None) => {}
                        Err(error) => tracing::warn!("harness notify failed: {error}"),
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    use axum::extract::State;
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::post;
    use axum::{Json, Router};
    use serde_json::{json, Value};

    fn done_event() -> ChatEvent {
        ChatEvent::Done {
            duration_ms: None,
            input_tokens: None,
            cache_read_tokens: None,
            cache_write_tokens: None,
            total_tokens: None,
            output_tokens: None,
            provider: None,
            model: None,
            first_token_ms: None,
            decode_ms: None,
            context_window: None,
            pressure_tokens: None,
            system_tokens: None,
            tools_tokens: None,
            message_tokens: None,
            skills_tokens: None,
            mcp_tokens: None,
            subagent_tokens: None,
        }
    }

    #[test]
    fn event_mapping_covers_done_schedule_and_approval_only() {
        let done = notify_job_for_event(&done_event()).expect("done maps");
        assert_eq!(done.kind, NotifyKind::ChatDone);
        assert!(!done.event_id.is_empty());
        assert_ne!(
            notify_job_for_event(&done_event()).unwrap().event_id,
            done.event_id,
            "each done occurrence needs a unique id"
        );

        let schedule = ChatEvent::ScheduleTrigger {
            schedule: json!({"id": "sch_123", "title": "drink water"}),
            occurrence_at: 1_700_000_000,
        };
        let job = notify_job_for_event(&schedule).unwrap();
        assert_eq!(job.kind, NotifyKind::ScheduleReminder);
        assert_eq!(job.event_id, "sch_123:1700000000");

        let approval = ChatEvent::ApprovalAsk {
            request_id: "req_abc".into(),
            tool_name: "bash".into(),
            permissions: "danger-full-access".into(),
            justification: "needs network".into(),
            command: Some("curl example.com".into()),
            rememberable: true,
            task_id: None,
        };
        let job = notify_job_for_event(&approval).unwrap();
        assert_eq!(job.kind, NotifyKind::ApprovalAsk);
        // Same source event id as the SSE approval request; no command/title.
        assert_eq!(job.event_id, "req_abc");

        assert!(notify_job_for_event(&ChatEvent::TextDelta { delta: "hi".into() }).is_none());
        assert!(notify_job_for_event(&ChatEvent::TurnStart { turn: 1 }).is_none());
    }

    #[test]
    fn notify_requires_env_url_matching_enrollment_and_credential() {
        let mut config = NodeSyncConfig {
            server_url: Some("https://chat.example.com".into()),
            device_credential: Some("xgd_abc123".into()),
            ..Default::default()
        };
        assert!(notify_target_from(None, &config).is_none());
        assert!(notify_target_from(Some("   "), &config).is_none());
        assert!(notify_target_from(Some("https://other.example.com"), &config).is_none());
        let target = notify_target_from(Some("https://chat.example.com/"), &config).unwrap();
        assert_eq!(target.server_url, "https://chat.example.com");
        assert_eq!(target.device_credential, "xgd_abc123");

        config.device_credential = None;
        assert!(notify_target_from(Some("https://chat.example.com"), &config).is_none());
        config.device_credential = Some("xg_not_a_device_credential".into());
        assert!(notify_target_from(Some("https://chat.example.com"), &config).is_none());
        config.server_url = None;
        config.device_credential = Some("xgd_abc123".into());
        assert!(notify_target_from(Some("https://chat.example.com"), &config).is_none());
    }

    struct Capture {
        request: Mutex<Option<(Option<String>, Value)>>,
    }

    async fn spawn_notify_server(
        status: StatusCode,
        body: &'static str,
        delay: Duration,
    ) -> (String, Arc<Capture>, tokio::task::JoinHandle<()>) {
        let capture = Arc::new(Capture {
            request: Mutex::new(None),
        });
        let router = Router::new()
            .route(
                "/v1/harness/notify",
                post(
                    move |State(capture): State<Arc<Capture>>,
                          headers: HeaderMap,
                          Json(payload): Json<Value>| async move {
                        if !delay.is_zero() {
                            tokio::time::sleep(delay).await;
                        }
                        let auth = headers
                            .get("authorization")
                            .and_then(|value| value.to_str().ok())
                            .map(str::to_string);
                        *capture.request.lock().unwrap() = Some((auth, payload));
                        (status, body)
                    },
                ),
            )
            .with_state(capture.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        (format!("http://{addr}"), capture, task)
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
    async fn unconfigured_notify_makes_no_external_request() {
        let (base, capture, task) =
            spawn_notify_server(StatusCode::OK, r#"{"ok":true}"#, Duration::ZERO).await;
        // Even if a capture server is reachable, no target means no request.
        let _ = base;
        let payload = NotifyPayload {
            kind: "chat_done".into(),
            harness_id: "h_node_1".into(),
            event_id: "evt_none".into(),
        };
        let result = maybe_send_notify(&test_client(), None, &payload, Duration::from_secs(1))
            .await
            .unwrap();
        assert_eq!(result, None);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(capture.request.lock().unwrap().is_none());
        task.abort();
    }

    #[tokio::test]
    async fn notify_request_shape_uses_only_kind_harness_id_and_event_id() {
        let (base, capture, task) =
            spawn_notify_server(StatusCode::OK, r#"{"ok":true}"#, Duration::ZERO).await;
        let target = NotifyTarget {
            server_url: base,
            device_credential: "xgd_test_credential".into(),
        };
        let payload = NotifyPayload {
            kind: NotifyKind::ApprovalAsk.as_str().into(),
            harness_id: "h_node_1".into(),
            event_id: "req_abc".into(),
        };
        let status = send_notify(&test_client(), &target, &payload, Duration::from_secs(2))
            .await
            .unwrap();
        assert_eq!(status, 200);
        let (auth, body) = capture.request.lock().unwrap().clone().unwrap();
        assert_eq!(auth.as_deref(), Some("Bearer xgd_test_credential"));
        assert_eq!(
            body,
            json!({
                "kind": "approval_ask",
                "harness_id": "h_node_1",
                "event_id": "req_abc",
            })
        );
        assert_eq!(body.as_object().unwrap().len(), 3);
        task.abort();
    }

    #[tokio::test]
    async fn notify_failure_and_timeout_are_isolated_errors() {
        let (base, _capture, task) =
            spawn_notify_server(StatusCode::INTERNAL_SERVER_ERROR, "boom", Duration::ZERO).await;
        let target = NotifyTarget {
            server_url: base,
            device_credential: "xgd_test".into(),
        };
        let payload = NotifyPayload {
            kind: "chat_done".into(),
            harness_id: "h".into(),
            event_id: "e".into(),
        };
        let error = send_notify(&test_client(), &target, &payload, Duration::from_secs(2))
            .await
            .unwrap_err();
        assert!(error.contains("500"), "{error}");
        task.abort();

        let (base, _capture, task) =
            spawn_notify_server(StatusCode::OK, "{}", Duration::from_millis(500)).await;
        let target = NotifyTarget {
            server_url: base,
            device_credential: "xgd_test".into(),
        };
        let started = std::time::Instant::now();
        let error = send_notify(&test_client(), &target, &payload, Duration::from_millis(20))
            .await
            .unwrap_err();
        assert!(error.contains("timed out"), "{error}");
        assert!(started.elapsed() < Duration::from_millis(400));
        task.abort();

        // Connection failure is an error, not a panic.
        let target = NotifyTarget {
            server_url: "http://127.0.0.1:1".into(),
            device_credential: "xgd_test".into(),
        };
        assert!(send_notify(
            &test_client(),
            &target,
            &payload,
            Duration::from_millis(300)
        )
        .await
        .is_err());
    }
}
