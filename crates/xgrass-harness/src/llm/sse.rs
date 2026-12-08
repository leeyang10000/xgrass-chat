//! Shared HTTP/SSE streaming plumbing for the provider adapters.

use std::collections::VecDeque;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures::Stream;
use reqwest::Response;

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
}

type InnerStream = Pin<Box<dyn Stream<Item = Result<Vec<u8>, reqwest::Error>> + Send>>;

/// A stream over one SSE HTTP body, fed into a provider parser.
pub(crate) struct SseStream<P> {
    inner: InnerStream,
    parser: P,
    queue: VecDeque<StreamChunk>,
    line: Vec<u8>,
    done: bool,
    cancel: Option<tokio_util::sync::CancellationToken>,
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
            cancel,
        }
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
            if !self.parser.is_done() {
                self.parser.finish(out, None);
            }
            return Ok(());
        }
        self.parser.line(payload, out)
    }

    fn finish(&mut self) {
        if self.done {
            return;
        }
        let mut out = Vec::new();
        self.parser.finish(&mut out, None);
        self.queue.extend(out);
        self.done = true;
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
            if self.cancel.as_ref().is_some_and(|token| token.is_cancelled()) {
                self.abort();
                continue;
            }
            match self.inner.as_mut().poll_next(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => {
                    if !self.line.is_empty() {
                        let line = std::mem::take(&mut self.line);
                        let line = String::from_utf8_lossy(&line).into_owned();
                        let mut out = Vec::new();
                        let _ = self.process_line(line.trim_end_matches('\r'), &mut out);
                        self.queue.extend(out);
                    }
                    self.finish();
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
                    } else if self.parser.is_done() {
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

/// Send one JSON POST and return a successful response.
pub(crate) async fn post_json(
    client: &reqwest::Client,
    url: &str,
    body: &serde_json::Value,
    headers: Vec<(String, String)>,
    provider: &str,
) -> Result<Response, LlmError> {
    let mut request = client.post(url).json(body);
    for (name, value) in headers {
        request = request.header(name, value);
    }
    let response = request.send().await.map_err(|error| {
        LlmError::code(codes::TRANSPORT, format!("provider \"{provider}\": {error}"))
    })?;
    let status = response.status();
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        let mut failure = LlmFailure::new(
            codes::PROVIDER_HTTP,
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
        return Err(LlmError::new(failure));
    }
    Ok(response)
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
