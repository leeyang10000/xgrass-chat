//! Shared HTTP/SSE streaming plumbing for the provider adapters.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use futures::Stream;
use reqwest::{RequestBuilder, Response, StatusCode};
use tokio_util::sync::CancellationToken;

use crate::llm::{codes, FinishReason, LlmError, LlmFailure, StreamChunk};

/// One provider stream parser: consume `data:` payloads and emit chunks.
pub(crate) trait SseParser: Send {
    /// Consume one SSE data payload.
    fn line(&mut self, data: &str, out: &mut Vec<StreamChunk>) -> Result<(), LlmError>;
    /// Close open blocks and emit usage + terminal finish.
    fn finish(&mut self, out: &mut Vec<StreamChunk>, forced: Option<FinishReason>);
    /// Whether a terminal event was already seen.
    fn is_done(&self) -> bool {
        false
    }
    /// Whether the stream saw any terminal signal (finish reason, `[DONE]`,
    /// or the protocol's end event). A clean EOF without one is premature.
    fn has_terminal_signal(&self) -> bool {
        self.is_done()
    }
}

/// Error text used when an HTTP response body ends before any end marker.
pub(crate) const PREMATURE_EOF_MESSAGE: &str = "stream closed before end marker";

/// Transport failure for a response body that closed without an end marker.
pub(crate) fn premature_eof_failure() -> LlmFailure {
    LlmFailure::new(codes::TRANSPORT, PREMATURE_EOF_MESSAGE)
}

/// Default idle timeout when explicitly enabled without a numeric value.
/// Wide on purpose: hidden reasoning models can stay silent for minutes.
pub(crate) const DEFAULT_STREAM_IDLE_TIMEOUT_MS: u64 = 600_000;

/// `XGRASS_SSE_IDLE_TIMEOUT_MS` (or `XGRASS_STREAM_IDLE_TIMEOUT_MS`) configures
/// the per-stream idle timeout. Unset, empty, `0` and `off` keep it disabled;
/// `default`/`on` select the wide ten-minute default.
pub(crate) fn configured_stream_idle_timeout() -> Option<Duration> {
    let raw = [
        "XGRASS_SSE_IDLE_TIMEOUT_MS",
        "XGRASS_STREAM_IDLE_TIMEOUT_MS",
    ]
    .iter()
    .find_map(|name| std::env::var(name).ok())?;
    let raw = raw.trim();
    if raw.is_empty() || raw == "0" || raw.eq_ignore_ascii_case("off") {
        return None;
    }
    if raw.eq_ignore_ascii_case("default") || raw.eq_ignore_ascii_case("on") {
        return Some(Duration::from_millis(DEFAULT_STREAM_IDLE_TIMEOUT_MS));
    }
    raw.parse::<u64>()
        .ok()
        .filter(|millis| *millis > 0)
        .map(Duration::from_millis)
}

/// Resets a per-stream timer whenever bytes arrive; poll it while the body is
/// idle. With no timeout configured it never wakes.
pub(crate) struct IdleWatch {
    timeout: Option<Duration>,
    sleep: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl IdleWatch {
    pub(crate) fn new(timeout: Option<Duration>) -> Self {
        let mut watch = Self {
            timeout,
            sleep: None,
        };
        watch.reset();
        watch
    }

    pub(crate) fn reset(&mut self) {
        self.sleep = self
            .timeout
            .map(|duration| Box::pin(tokio::time::sleep(duration)) as Pin<Box<tokio::time::Sleep>>);
    }

    pub(crate) fn poll_expired(&mut self, cx: &mut Context<'_>) -> bool {
        match self.sleep.as_mut() {
            Some(sleep) => sleep.as_mut().poll(cx).is_ready(),
            None => false,
        }
    }

    /// The failure reason when the idle timer fires.
    pub(crate) fn failure(&self) -> FinishReason {
        FinishReason::Error {
            failure: LlmFailure::new(
                codes::TRANSPORT,
                format!(
                    "stream idle for {} ms",
                    self.timeout.unwrap_or_default().as_millis()
                ),
            ),
        }
    }
}

type InnerStream = Pin<Box<dyn Stream<Item = Result<Vec<u8>, reqwest::Error>> + Send>>;

/// Makes an HTTP-body stream notice cancellation even while the transport is
/// idle. Polling the token's future registers the task, so a `Pending` body
/// wakes on `cancel()` instead of waiting for the next byte.
pub(crate) struct CancellationWaker {
    token: Option<CancellationToken>,
    wait: Option<Pin<Box<dyn Future<Output = ()> + Send>>>,
}

impl CancellationWaker {
    pub(crate) fn new(token: Option<CancellationToken>) -> Self {
        Self { token, wait: None }
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.token
            .as_ref()
            .is_some_and(|token| token.is_cancelled())
    }

    /// Whether the token has fired; otherwise registers `cx` for its wake-up.
    pub(crate) fn poll_cancelled(&mut self, cx: &mut Context<'_>) -> bool {
        let Some(token) = self.token.as_ref() else {
            return false;
        };
        if token.is_cancelled() {
            return true;
        }
        let wait = self
            .wait
            .get_or_insert_with(|| Box::pin(token.clone().cancelled_owned()));
        wait.as_mut().poll(cx).is_ready()
    }
}

/// A stream over one SSE HTTP body, fed into a provider parser.
pub(crate) struct SseStream<P> {
    inner: InnerStream,
    parser: P,
    queue: VecDeque<StreamChunk>,
    line: Vec<u8>,
    done: bool,
    cancel: CancellationWaker,
    idle: IdleWatch,
}

impl<P: SseParser> SseStream<P> {
    /// Build a stream from a successful HTTP response.
    pub fn new(
        response: Response,
        parser: P,
        cancel: Option<tokio_util::sync::CancellationToken>,
    ) -> Self {
        use futures::StreamExt;
        Self {
            inner: Box::pin(
                response
                    .bytes_stream()
                    .map(|item| item.map(|bytes| bytes.to_vec())),
            ),
            parser,
            queue: VecDeque::new(),
            line: Vec::new(),
            done: false,
            cancel: CancellationWaker::new(cancel),
            idle: IdleWatch::new(configured_stream_idle_timeout()),
        }
    }

    /// Override the idle timeout for this stream.
    pub(crate) fn with_idle_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.idle = IdleWatch::new(timeout);
        self
    }

    fn feed(&mut self, bytes: &[u8]) -> Result<(), LlmError> {
        let mut out = Vec::new();
        for &byte in bytes {
            if byte == b'\n' {
                let line = std::mem::take(&mut self.line);
                let line = String::from_utf8_lossy(&line);
                self.process_line(line.trim_end_matches('\r'), &mut out)?;
            } else {
                self.line.push(byte);
            }
        }
        self.queue.extend(out);
        Ok(())
    }

    fn process_line(&mut self, line: &str, out: &mut Vec<StreamChunk>) -> Result<(), LlmError> {
        let Some(payload) = line.strip_prefix("data:") else {
            return Ok(());
        };
        let payload = payload.trim_start();
        if payload.is_empty() {
            return Ok(());
        }
        if payload == "[DONE]" {
            let forced = if self.parser.has_terminal_signal() {
                None
            } else {
                Some(FinishReason::Stop)
            };
            self.parser.finish(out, forced);
            self.done = true;
            return Ok(());
        }
        self.parser.line(payload, out)
    }

    fn abort(&mut self) {
        if self.done {
            return;
        }
        let mut out = Vec::new();
        self.parser.finish(
            &mut out,
            Some(FinishReason::Aborted {
                failure: LlmFailure::new(codes::ABORTED, "request aborted"),
            }),
        );
        self.queue.extend(out);
        self.done = true;
    }
}

impl<P: SseParser + Unpin> Stream for SseStream<P> {
    type Item = Result<StreamChunk, LlmError>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        loop {
            if let Some(chunk) = self.queue.pop_front() {
                return Poll::Ready(Some(Ok(chunk)));
            }
            if self.done {
                return Poll::Ready(None);
            }
            if self.cancel.is_cancelled() {
                self.abort();
                continue;
            }
            match self.inner.as_mut().poll_next(cx) {
                Poll::Pending => {
                    if self.cancel.poll_cancelled(cx) {
                        continue;
                    }
                    if self.idle.poll_expired(cx) {
                        let forced = self.idle.failure();
                        let mut out = Vec::new();
                        self.parser.finish(&mut out, Some(forced));
                        self.queue.extend(out);
                        self.done = true;
                        continue;
                    }
                    return Poll::Pending;
                }
                Poll::Ready(None) => {
                    if !self.line.is_empty() {
                        let line = std::mem::take(&mut self.line);
                        let line = String::from_utf8_lossy(&line).into_owned();
                        let mut out = Vec::new();
                        let _ = self.process_line(line.trim_end_matches('\r'), &mut out);
                        self.queue.extend(out);
                    }
                    if !self.done {
                        let forced = if self.parser.has_terminal_signal() {
                            None
                        } else {
                            Some(FinishReason::Error {
                                failure: premature_eof_failure(),
                            })
                        };
                        let mut out = Vec::new();
                        self.parser.finish(&mut out, forced);
                        self.queue.extend(out);
                        self.done = true;
                    }
                }
                Poll::Ready(Some(Err(error))) => {
                    let mut out = Vec::new();
                    self.parser.finish(
                        &mut out,
                        Some(FinishReason::Error {
                            failure: LlmFailure::new(codes::TRANSPORT, error.to_string()),
                        }),
                    );
                    self.queue.extend(out);
                    self.done = true;
                }
                Poll::Ready(Some(Ok(bytes))) => {
                    self.idle.reset();
                    if let Err(error) = self.feed(&bytes) {
                        let mut out = Vec::new();
                        self.parser.finish(
                            &mut out,
                            Some(FinishReason::Error {
                                failure: error.failure.clone(),
                            }),
                        );
                        self.queue.extend(out);
                        self.done = true;
                    } else if !self.done && self.parser.is_done() {
                        let mut out = Vec::new();
                        self.parser.finish(&mut out, None);
                        self.queue.extend(out);
                        self.done = true;
                    }
                }
            }
        }
    }
}

/// How many times one transport failure may be retried before the turn fails.
const MAX_RETRIES: usize = 3;
/// Delays after the first, second and third failure.
const BACKOFF: [Duration; MAX_RETRIES] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RetryMode {
    /// Only connection failures, timeouts, 5xx and 429 are retried.
    Normal,
    /// Every 4xx except 400/401/403 is retried as well.
    Always,
}

impl RetryMode {
    pub(crate) fn from_setting(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("always") => Self::Always,
            _ => Self::Normal,
        }
    }
}

/// Send one request, retrying the transport failures that a later attempt can
/// plausibly survive. The caller's cancellation token stops both an in-flight
/// attempt and the backoff sleep immediately.
pub(crate) async fn send_with_retry(
    request: RequestBuilder,
    provider: &str,
    retry_mode: Option<&str>,
    cancel: Option<&CancellationToken>,
) -> Result<Response, LlmError> {
    let mode = RetryMode::from_setting(retry_mode);
    let mut retries = 0usize;
    loop {
        if cancel.is_some_and(CancellationToken::is_cancelled) {
            return Err(aborted());
        }
        let Some(attempt) = request.try_clone() else {
            return Err(LlmError::code(
                codes::INVALID_REQUEST,
                format!("provider \"{provider}\": request body cannot be replayed"),
            ));
        };
        let result = match cancel {
            Some(token) => tokio::select! {
                biased;
                _ = token.cancelled() => return Err(aborted()),
                result = attempt.send() => result,
            },
            None => attempt.send().await,
        };

        match result {
            Ok(response) if response.status().is_success() => return Ok(response),
            Ok(response) => {
                let status = response.status();
                let retry_after = (status == StatusCode::TOO_MANY_REQUESTS)
                    .then(|| retry_after_ms(&response))
                    .flatten();
                let text = response.text().await.unwrap_or_default();
                if !is_retryable_status(status, mode) || retries >= MAX_RETRIES {
                    return Err(http_error(provider, status, retry_after, &text));
                }
                let delay = retry_after
                    .map(Duration::from_millis)
                    .unwrap_or_else(|| backoff(retries));
                retries += 1;
                sleep_or_cancel(delay, cancel).await?;
            }
            Err(error) => {
                if cancel.is_some_and(CancellationToken::is_cancelled) {
                    return Err(aborted());
                }
                let transient = error.is_timeout() || error.is_connect();
                if !transient || retries >= MAX_RETRIES {
                    return Err(LlmError::code(
                        codes::TRANSPORT,
                        format!("provider \"{provider}\": {error}"),
                    ));
                }
                let delay = backoff(retries);
                retries += 1;
                sleep_or_cancel(delay, cancel).await?;
            }
        }
    }
}

fn backoff(retries: usize) -> Duration {
    BACKOFF
        .get(retries)
        .copied()
        .unwrap_or_else(|| *BACKOFF.last().expect("backoff table"))
}

fn is_retryable_status(status: StatusCode, mode: RetryMode) -> bool {
    if status == StatusCode::TOO_MANY_REQUESTS
        || status == StatusCode::REQUEST_TIMEOUT
        || status.is_server_error()
    {
        return true;
    }
    // `always` covers the rest of the 4xx family, but a bad key or a
    // malformed request will never succeed on a later attempt.
    mode == RetryMode::Always
        && status.is_client_error()
        && !matches!(
            status,
            StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        )
}

fn retry_after_ms(response: &Response) -> Option<u64> {
    response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(|seconds| seconds.saturating_mul(1_000))
}

fn http_error(
    provider: &str,
    status: StatusCode,
    retry_after_ms: Option<u64>,
    body: &str,
) -> LlmError {
    let mut text: String = body.trim().chars().take(500).collect();
    if body.trim().chars().count() > 500 {
        text.push('…');
    }
    let code = if is_context_window_error(status, body) {
        codes::CONTEXT_WINDOW_EXCEEDED
    } else {
        codes::PROVIDER_HTTP
    };
    let mut failure = LlmFailure::new(
        code,
        format!(
            "provider \"{provider}\" returned HTTP {}{}",
            status.as_u16(),
            if text.is_empty() {
                String::new()
            } else {
                format!(": {text}")
            }
        ),
    );
    failure.status = Some(status.as_u16());
    failure.provider_retry_after_ms = retry_after_ms;
    LlmError::new(failure)
}

/// Whether one rejected request means the prompt exceeded the model's context
/// window. OpenAI, DeepSeek, Anthropic and Google spell this differently, so
/// the body text decides, constrained to statuses a capacity error can use.
pub(crate) fn is_context_window_error(status: StatusCode, body: &str) -> bool {
    if !matches!(
        status,
        StatusCode::BAD_REQUEST | StatusCode::PAYLOAD_TOO_LARGE | StatusCode::UNPROCESSABLE_ENTITY
    ) {
        return false;
    }
    let body = body.to_ascii_lowercase();
    [
        "context_length_exceeded",
        "maximum context length",
        "context window",
        "prompt is too long",
        "input is too long",
        "too many tokens",
        "reduce the length",
        "exceeds the maximum",
    ]
    .iter()
    .any(|marker| body.contains(marker))
}

fn aborted() -> LlmError {
    LlmError::code(codes::ABORTED, "request aborted")
}

async fn sleep_or_cancel(
    delay: Duration,
    cancel: Option<&CancellationToken>,
) -> Result<(), LlmError> {
    match cancel {
        Some(token) => tokio::select! {
            biased;
            _ = token.cancelled() => Err(aborted()),
            _ = tokio::time::sleep(delay) => Ok(()),
        },
        None => {
            tokio::time::sleep(delay).await;
            Ok(())
        }
    }
}

/// Send one JSON POST and return a successful response.
pub(crate) async fn post_json(
    url: &str,
    body: &serde_json::Value,
    headers: Vec<(String, String)>,
    provider: &str,
    retry_mode: Option<&str>,
    cancel: Option<&CancellationToken>,
) -> Result<Response, LlmError> {
    let client = crate::http::client().map_err(|error| {
        LlmError::code(
            codes::INVALID_REQUEST,
            format!("provider \"{provider}\": {error}"),
        )
    })?;
    let mut request = client.post(url).json(body);
    for (name, value) in headers {
        request = request.header(name, value);
    }
    send_with_retry(request, provider, retry_mode, cancel).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_overflow_bodies_map_to_the_recovery_code() {
        for body in [
            "{\"error\":{\"code\":\"context_length_exceeded\"}}",
            "This model's maximum context length is 128000 tokens",
            "prompt is too long: 250000 tokens",
        ] {
            let error = http_error("p", StatusCode::BAD_REQUEST, None, body);
            assert_eq!(error.code_str(), codes::CONTEXT_WINDOW_EXCEEDED);
        }
        let error = http_error("p", StatusCode::BAD_REQUEST, None, "invalid api key");
        assert_eq!(error.code_str(), codes::PROVIDER_HTTP);
        assert!(!is_context_window_error(
            StatusCode::UNAUTHORIZED,
            "context_length_exceeded"
        ));
    }

    #[test]
    fn transient_statuses_retry_in_the_default_mode() {
        for status in [
            StatusCode::INTERNAL_SERVER_ERROR,
            StatusCode::BAD_GATEWAY,
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::TOO_MANY_REQUESTS,
            StatusCode::REQUEST_TIMEOUT,
        ] {
            assert!(is_retryable_status(status, RetryMode::Normal), "{status}");
        }
        // A bad key or malformed request fails immediately.
        for status in [
            StatusCode::BAD_REQUEST,
            StatusCode::UNAUTHORIZED,
            StatusCode::FORBIDDEN,
            StatusCode::NOT_FOUND,
        ] {
            assert!(!is_retryable_status(status, RetryMode::Normal), "{status}");
        }
    }

    #[test]
    fn always_retries_non_auth_4xx() {
        assert!(is_retryable_status(
            StatusCode::NOT_FOUND,
            RetryMode::Always
        ));
        assert!(is_retryable_status(
            StatusCode::UNPROCESSABLE_ENTITY,
            RetryMode::Always
        ));
        for status in [
            StatusCode::BAD_REQUEST,
            StatusCode::UNAUTHORIZED,
            StatusCode::FORBIDDEN,
        ] {
            assert!(!is_retryable_status(status, RetryMode::Always), "{status}");
        }
    }

    #[test]
    fn retry_mode_setting_falls_back_to_normal() {
        assert_eq!(RetryMode::from_setting(None), RetryMode::Normal);
        assert_eq!(RetryMode::from_setting(Some("")), RetryMode::Normal);
        assert_eq!(RetryMode::from_setting(Some("normal")), RetryMode::Normal);
        assert_eq!(RetryMode::from_setting(Some("always")), RetryMode::Always);
    }
}

/// Map one provider wire stop reason to the neutral finish reason.
pub(crate) fn stop_reason(reason: Option<&str>, has_tool_calls: bool) -> FinishReason {
    match reason {
        Some("tool_calls") | Some("tool_use") | Some("toolUse") | Some("tool-calls") => {
            FinishReason::ToolCalls
        }
        Some("length") | Some("max_tokens") | Some("max_output_tokens") | Some("MAX_TOKENS") => {
            FinishReason::MaxTokens
        }
        Some("aborted") => FinishReason::Aborted {
            failure: LlmFailure::new(codes::ABORTED, "request aborted"),
        },
        Some("error") => FinishReason::Error {
            failure: LlmFailure::new(codes::PROVIDER_PROTOCOL, "provider reported an error"),
        },
        _ if has_tool_calls => FinishReason::ToolCalls,
        _ => FinishReason::Stop,
    }
}
