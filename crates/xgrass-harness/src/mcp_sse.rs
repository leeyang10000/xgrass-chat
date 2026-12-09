//! Legacy HTTP+SSE MCP client transport (protocol revision 2024-11-05).
//!
//! `rmcp` dropped this deprecated transport, but plenty of deployed servers
//! still use it: a `GET /sse` event stream announces a POST message endpoint in
//! an `endpoint` event, then every outgoing JSON-RPC message is POSTed there.
//! Streamable HTTP lives in `rmcp::transport`; this module only covers the
//! legacy two-endpoint shape.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use eventsource_stream::Eventsource;
use futures::StreamExt;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ACCEPT, CONTENT_TYPE};
use reqwest::Url;
use rmcp::service::{RxJsonRpcMessage, TxJsonRpcMessage};
use rmcp::transport::Transport;
use rmcp::RoleClient;
use tokio::sync::{mpsc, oneshot};

const DEFAULT_RETRY: Duration = Duration::from_secs(3);
const LAST_EVENT_ID: HeaderName = HeaderName::from_static("last-event-id");

/// A legacy SSE transport failure.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct SseTransportError(String);

impl SseTransportError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

type SseResult<T> = Result<T, SseTransportError>;

/// Endpoint announced by the server's initial `endpoint` event.
#[derive(Default)]
struct Shared {
    endpoint: Mutex<Option<Url>>,
}

impl Shared {
    fn endpoint(&self) -> Option<Url> {
        self.endpoint
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set_endpoint(&self, endpoint: Url) {
        *self.endpoint.lock().unwrap_or_else(PoisonError::into_inner) = Some(endpoint);
    }
}

/// Client transport for the legacy HTTP+SSE protocol.
pub struct SseClientTransport {
    client: reqwest::Client,
    headers: HeaderMap,
    shared: Arc<Shared>,
    messages: mpsc::UnboundedReceiver<RxJsonRpcMessage<RoleClient>>,
    reader: ReaderTask,
}

impl SseClientTransport {
    /// Open the event stream and wait for the `endpoint` event.
    pub async fn connect(url: &str, headers: &BTreeMap<String, String>) -> Result<Self, String> {
        let url = Url::parse(url).map_err(|error| format!("invalid SSE URL {url:?}: {error}"))?;
        let headers = header_map(headers)?;
        let client = reqwest::Client::new();
        let shared = Arc::new(Shared::default());
        let (endpoint_tx, endpoint_rx) = oneshot::channel();
        let (messages_tx, messages_rx) = mpsc::unbounded_channel();

        let response = open(&client, &url, &headers, None)
            .await
            .map_err(|error| error.to_string())?;
        let reader = ReaderTask(tokio::spawn(run_reader(
            client.clone(),
            url,
            headers.clone(),
            shared.clone(),
            messages_tx,
            Some(endpoint_tx),
            response,
        )));

        match endpoint_rx.await {
            Ok(Ok(())) => Ok(Self {
                client,
                headers,
                shared,
                messages: messages_rx,
                reader,
            }),
            Ok(Err(message)) => {
                reader.0.abort();
                Err(message.to_string())
            }
            Err(_) => {
                reader.0.abort();
                Err("SSE error: stream ended before the endpoint event".into())
            }
        }
    }
}

impl Transport<RoleClient> for SseClientTransport {
    type Error = SseTransportError;

    fn send(
        &mut self,
        item: TxJsonRpcMessage<RoleClient>,
    ) -> impl Future<Output = SseResult<()>> + Send + 'static {
        let endpoint = self.shared.endpoint();
        let request = endpoint.map(|endpoint| {
            self.client
                .post(endpoint)
                .headers(self.headers.clone())
                .header(CONTENT_TYPE, "application/json")
                .json(&item)
        });
        async move {
            let Some(request) = request else {
                return Err(SseTransportError::new(
                    "SSE error: the transport is not connected",
                ));
            };
            let response = request
                .send()
                .await
                .map_err(|error| SseTransportError::new(format!("SSE POST failed: {error}")))?;
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            if status.is_success() {
                Ok(())
            } else {
                Err(SseTransportError::new(format!(
                    "SSE POST failed (HTTP {}): {text}",
                    status.as_u16()
                )))
            }
        }
    }

    fn receive(&mut self) -> impl Future<Output = Option<RxJsonRpcMessage<RoleClient>>> + Send {
        self.messages.recv()
    }

    fn close(&mut self) -> impl Future<Output = SseResult<()>> + Send {
        self.reader.0.abort();
        self.messages.close();
        std::future::ready(Ok(()))
    }
}

struct ReaderTask(tokio::task::JoinHandle<()>);

impl Drop for ReaderTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn header_map(headers: &BTreeMap<String, String>) -> Result<HeaderMap, String> {
    let mut map = HeaderMap::new();
    for (name, value) in headers {
        let header = HeaderName::from_bytes(name.as_bytes())
            .map_err(|error| format!("invalid header name {name:?}: {error}"))?;
        let value = HeaderValue::from_str(value)
            .map_err(|error| format!("invalid value for header {name:?}: {error}"))?;
        map.insert(header, value);
    }
    Ok(map)
}

fn resolve_endpoint(base: &Url, data: &str) -> Result<Url, SseTransportError> {
    let endpoint = base.join(data).map_err(|error| {
        SseTransportError::new(format!("invalid SSE endpoint {data:?}: {error}"))
    })?;
    if endpoint.origin() != base.origin() {
        return Err(SseTransportError::new(format!(
            "SSE endpoint origin does not match the connection origin: {}",
            endpoint.origin().ascii_serialization()
        )));
    }
    Ok(endpoint)
}

enum OpenError {
    Status(u16),
    Network(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Status(status) => write!(f, "SSE error: HTTP {status}"),
            OpenError::Network(message) => write!(f, "SSE error: {message}"),
        }
    }
}

async fn open(
    client: &reqwest::Client,
    url: &Url,
    headers: &HeaderMap,
    last_event_id: Option<&str>,
) -> Result<reqwest::Response, OpenError> {
    let mut request = client
        .get(url.clone())
        .headers(headers.clone())
        .header(ACCEPT, "text/event-stream");
    if let Some(id) = last_event_id {
        request = request.header(LAST_EVENT_ID, id);
    }
    let response = request
        .send()
        .await
        .map_err(|error| OpenError::Network(error.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(OpenError::Status(status.as_u16()));
    }
    Ok(response)
}

/// Reconnect state kept across streams, like a browser `EventSource`.
struct Resume {
    last_event_id: Option<String>,
    retry: Duration,
}

impl Default for Resume {
    fn default() -> Self {
        Self {
            last_event_id: None,
            retry: DEFAULT_RETRY,
        }
    }
}

enum Flow {
    Continue,
    Stop,
}

async fn run_reader(
    client: reqwest::Client,
    url: Url,
    headers: HeaderMap,
    shared: Arc<Shared>,
    messages: mpsc::UnboundedSender<RxJsonRpcMessage<RoleClient>>,
    mut endpoint: Option<oneshot::Sender<Result<(), SseTransportError>>>,
    mut response: reqwest::Response,
) {
    let mut resume = Resume::default();
    loop {
        if let Flow::Stop = read_stream(
            &url,
            &shared,
            &messages,
            &mut endpoint,
            &mut resume,
            response,
        )
        .await
        {
            return;
        }
        if let Some(sender) = endpoint.take() {
            let _ = sender.send(Err(SseTransportError::new(
                "SSE error: stream ended before the endpoint event",
            )));
            return;
        }
        loop {
            tokio::time::sleep(resume.retry).await;
            if messages.is_closed() {
                return;
            }
            match open(&client, &url, &headers, resume.last_event_id.as_deref()).await {
                Ok(next) => {
                    response = next;
                    break;
                }
                Err(OpenError::Status(_)) => return,
                Err(OpenError::Network(_)) => continue,
            }
        }
    }
}

async fn read_stream(
    base_url: &Url,
    shared: &Shared,
    messages: &mpsc::UnboundedSender<RxJsonRpcMessage<RoleClient>>,
    endpoint: &mut Option<oneshot::Sender<Result<(), SseTransportError>>>,
    resume: &mut Resume,
    response: reqwest::Response,
) -> Flow {
    let mut events = response.bytes_stream().eventsource();
    while let Some(event) = events.next().await {
        let event = match event {
            Ok(event) => event,
            Err(_) => return Flow::Continue,
        };
        if let Some(retry) = event.retry {
            resume.retry = retry;
        }
        if !event.id.is_empty() {
            resume.last_event_id = Some(event.id.clone());
        }
        if event.event == "endpoint" {
            let resolved = resolve_endpoint(base_url, &event.data);
            match resolved {
                Ok(url) => {
                    shared.set_endpoint(url);
                    if let Some(sender) = endpoint.take() {
                        let _ = sender.send(Ok(()));
                    }
                }
                Err(error) => {
                    if let Some(sender) = endpoint.take() {
                        let _ = sender.send(Err(error));
                    }
                    return Flow::Stop;
                }
            }
            continue;
        }
        if !(event.event.is_empty() || event.event == "message") {
            continue;
        }
        let Ok(message) = serde_json::from_str::<RxJsonRpcMessage<RoleClient>>(&event.data) else {
            continue;
        };
        if messages.send(message).is_err() {
            return Flow::Stop;
        }
    }
    Flow::Continue
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_the_announced_endpoint_against_the_stream_url() {
        let base = Url::parse("http://127.0.0.1:8080/sse").unwrap();
        let endpoint = resolve_endpoint(&base, "/messages?sessionId=1").unwrap();
        assert_eq!(
            endpoint.as_str(),
            "http://127.0.0.1:8080/messages?sessionId=1"
        );
        let error = resolve_endpoint(&base, "http://evil.test/messages").unwrap_err();
        assert!(error.to_string().contains("origin"));
    }

    #[test]
    fn builds_request_headers_from_the_config_map() {
        let mut headers = BTreeMap::new();
        headers.insert("Authorization".to_string(), "Bearer x".to_string());
        let map = header_map(&headers).unwrap();
        assert_eq!(map.get("authorization").unwrap(), "Bearer x");
    }
}
