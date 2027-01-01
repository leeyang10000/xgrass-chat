//! `openai-completions` adapter: the Chat Completions wire protocol.

use std::collections::{BTreeMap, VecDeque};
use std::pin::Pin;
use std::task::{Context, Poll};

use async_trait::async_trait;
use futures::{Stream, StreamExt};
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use serde_json::{json, Map, Value};

use crate::llm::sse::{
    configured_stream_idle_timeout, premature_eof_failure, send_with_retry, CancellationWaker,
    IdleWatch,
};
use crate::llm::{
    codes, FinishReason, GenerateOptions, LlmAdapter, LlmError, LlmStream, Message, ModelProfile,
    ProviderRoute, StreamChunk, TokenUsage, ToolSchema,
};

/// Adapter for the `openai-completions` api family.
#[derive(Default)]
pub struct OpenAiCompletionsAdapter;

#[async_trait]
impl LlmAdapter for OpenAiCompletionsAdapter {
    fn api(&self) -> &'static str {
        "openai-completions"
    }

    async fn stream(
        &self,
        route: &ProviderRoute,
        profile: &ModelProfile,
        options: GenerateOptions,
    ) -> Result<LlmStream, LlmError> {
        let url = format!("{}/chat/completions", route.base_url.trim_end_matches('/'));
        let client = crate::http::client().map_err(|error| {
            LlmError::code(
                codes::INVALID_REQUEST,
                format!("provider \"{}\": {error}", route.id),
            )
        })?;
        let mut request = client
            .post(&url)
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "text/event-stream")
            .json(&build_body(&options, profile));
        if !route.api_key.is_empty() {
            let key = crate::llm::sanitize_api_key(&route.api_key);
            request = request.header(AUTHORIZATION, format!("Bearer {key}"));
        }
        for (name, value) in &route.headers {
            request = request.header(name.as_str(), value.as_str());
        }
        if let Some(session_header) = opencode_session_header(route, &options) {
            request = request.header("x-opencode-session", session_header);
        }

        let idle_timeout = options
            .stream_idle_timeout
            .or_else(configured_stream_idle_timeout);
        let response = send_with_retry(
            request,
            &route.id,
            route.retry_mode.as_deref(),
            options.cancel.as_ref(),
        )
        .await?;
        finish_response(route, response, options.cancel, idle_timeout)
    }
}

/// Send one already-built JSON POST and parse it as Chat Completions SSE.
pub(crate) async fn request_chat_stream(
    route: &ProviderRoute,
    profile: &ModelProfile,
    options: GenerateOptions,
    url: &str,
    extra_headers: &[(&str, &str)],
    body: Option<Value>,
) -> Result<LlmStream, LlmError> {
    let body = body.unwrap_or_else(|| build_body(&options, profile));
    let client = crate::http::client().map_err(|error| {
        LlmError::code(
            codes::INVALID_REQUEST,
            format!("provider \"{}\": {error}", route.id),
        )
    })?;
    let mut request = client
        .post(url)
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "text/event-stream")
        .json(&body);
    if !route.api_key.is_empty() {
        let key = crate::llm::sanitize_api_key(&route.api_key);
        request = request.header(AUTHORIZATION, format!("Bearer {key}"));
    }
    for (name, value) in &route.headers {
        request = request.header(name.as_str(), value.as_str());
    }
    for (name, value) in extra_headers {
        request = request.header(*name, *value);
    }
    let idle_timeout = options
        .stream_idle_timeout
        .or_else(configured_stream_idle_timeout);
    let response = send_with_retry(
        request,
        &route.id,
        route.retry_mode.as_deref(),
        options.cancel.as_ref(),
    )
    .await?;
    finish_response(route, response, options.cancel, idle_timeout)
}

fn finish_response(
    route: &ProviderRoute,
    response: reqwest::Response,
    cancel: Option<tokio_util::sync::CancellationToken>,
    idle_timeout: Option<std::time::Duration>,
) -> Result<LlmStream, LlmError> {
    let status = response.status();
    if !status.is_success() {
        return Err(LlmError::new(crate::llm::LlmFailure {
            message: format!(
                "provider \"{}\" returned HTTP {}",
                route.id,
                status.as_u16()
            ),
            code: codes::PROVIDER_HTTP.into(),
            status: Some(status.as_u16()),
            provider_retry_after_ms: None,
            request_id: None,
        }));
    }
    let inner = response
        .bytes_stream()
        .map(|item| item.map(|bytes| bytes.to_vec()))
        .boxed();
    Ok(Box::pin(OpenAiChunkStream {
        inner,
        parser: Parser::default(),
        queue: VecDeque::new(),
        done: false,
        cancel: CancellationWaker::new(cancel),
        idle: IdleWatch::new(idle_timeout),
    }))
}

fn opencode_session_header(route: &ProviderRoute, options: &GenerateOptions) -> Option<String> {
    let host = reqwest::Url::parse(&route.base_url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned));
    let matches_route = route.id == "opencode"
        || route.id == "opencode-go"
        || host
            .as_deref()
            .is_some_and(|host| host.contains("opencode.ai"));
    if matches_route {
        options.session_id.clone()
    } else {
        None
    }
}

pub(crate) fn build_body(options: &GenerateOptions, profile: &ModelProfile) -> Value {
    let mut body = Map::new();
    body.insert("model".into(), json!(options.model));
    body.insert("stream".into(), json!(true));
    body.insert("stream_options".into(), json!({ "include_usage": true }));

    let mut messages = Vec::new();
    if let Some(system) = &options.system {
        if !system.is_empty() {
            messages.push(json!({ "role": "system", "content": system }));
        }
    }
    let mut pending_images = Vec::new();
    for message in &options.messages {
        if !matches!(message, Message::Tool { .. }) {
            flush_tool_images(&mut messages, &mut pending_images);
        }
        messages.extend(project_message(message));
        if let Message::Tool { content, .. } = message {
            pending_images.extend(
                content
                    .iter()
                    .filter_map(project_user_part)
                    .filter(|part| part.get("type").and_then(Value::as_str) == Some("image_url")),
            );
        }
    }
    flush_tool_images(&mut messages, &mut pending_images);
    body.insert("messages".into(), Value::Array(messages));

    if !options.tools.is_empty() {
        body.insert(
            "tools".into(),
            Value::Array(options.tools.iter().map(project_tool).collect()),
        );
        body.insert("tool_choice".into(), json!("auto"));
    }
    if let Some(temperature) = options.temperature {
        body.insert("temperature".into(), json!(temperature));
    }
    if let Some(max_tokens) = options.max_tokens.or(profile.max_tokens) {
        body.insert("max_tokens".into(), json!(max_tokens));
    }
    if !options.stop.is_empty() {
        body.insert("stop".into(), json!(options.stop));
    }
    if profile.supports_reasoning {
        apply_reasoning_fields(&mut body, options);
    }
    Value::Object(body)
}

fn apply_reasoning_fields(body: &mut Map<String, Value>, options: &GenerateOptions) {
    if let Some(policy) = &options.reasoning_policy {
        if policy.supports_explicit_toggle && policy.explicit {
            if policy.wire.is_none() {
                body.insert("thinking".into(), json!({ "type": "disabled" }));
            } else {
                body.insert("thinking".into(), json!({ "type": "enabled" }));
                if let Some(effort) = policy.wire.as_deref() {
                    if !effort.is_empty() && effort != "off" {
                        body.insert("reasoning_effort".into(), json!(effort));
                    }
                }
            }
            return;
        }
        if let Some(effort) = policy
            .wire
            .as_deref()
            .or(options.reasoning_effort.as_deref())
        {
            if !effort.is_empty() && effort != "off" {
                body.insert("reasoning_effort".into(), json!(effort));
            }
        }
        return;
    }
    if let Some(effort) = options.reasoning_effort.as_deref() {
        if !effort.is_empty() && effort != "off" {
            body.insert("reasoning_effort".into(), json!(effort));
        }
    }
}

fn project_tool(tool: &ToolSchema) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": tool.name,
            "description": tool.description,
            "parameters": tool.parameters,
        }
    })
}

fn project_message(message: &Message) -> Vec<Value> {
    match message {
        Message::System { content, .. } | Message::Developer { content, .. } => {
            vec![
                json!({ "role": "system", "content": crate::llm::extract_text_content(content, "\n") }),
            ]
        }
        Message::User { content, .. } => {
            let only_text = content
                .iter()
                .all(|block| matches!(block, crate::llm::ContentBlock::Text { .. }));
            let projected = if only_text {
                json!(crate::llm::extract_text_content(content, "\n"))
            } else {
                Value::Array(content.iter().filter_map(project_user_part).collect())
            };
            vec![json!({ "role": "user", "content": projected })]
        }
        Message::Assistant { content, .. } => {
            let text = crate::llm::extract_text_content(content, "");
            let tool_calls: Vec<Value> = content
                .iter()
                .filter_map(|block| match block {
                    crate::llm::ContentBlock::ToolCall {
                        id,
                        name,
                        arguments,
                    } => Some(json!({
                        "id": id,
                        "type": "function",
                        "function": { "name": name, "arguments": arguments }
                    })),
                    _ => None,
                })
                .collect();
            let mut entry = Map::new();
            entry.insert("role".into(), json!("assistant"));
            entry.insert(
                "content".into(),
                if text.is_empty() {
                    Value::Null
                } else {
                    json!(text)
                },
            );
            if !tool_calls.is_empty() {
                entry.insert("tool_calls".into(), Value::Array(tool_calls));
            }
            vec![Value::Object(entry)]
        }
        Message::Tool {
            content,
            tool_call_id,
            ..
        } => vec![json!({
            "role": "tool",
            "tool_call_id": tool_call_id,
            "content": crate::llm::tool_result_text(content),
        })],
    }
}

fn flush_tool_images(messages: &mut Vec<Value>, images: &mut Vec<Value>) {
    if images.is_empty() {
        return;
    }
    messages.push(json!({
        "role": "user",
        "content": std::mem::take(images),
    }));
}

fn project_user_part(block: &crate::llm::ContentBlock) -> Option<Value> {
    match block {
        crate::llm::ContentBlock::Text { text } => Some(json!({ "type": "text", "text": text })),
        crate::llm::ContentBlock::Image { attachment, .. } => {
            if let Some(data) = &attachment.data {
                let media_type = attachment
                    .media_type
                    .clone()
                    .unwrap_or_else(|| "image/png".into());
                Some(json!({
                    "type": "image_url",
                    "image_url": { "url": format!("data:{media_type};base64,{data}") }
                }))
            } else {
                let label = attachment
                    .path
                    .clone()
                    .unwrap_or_else(|| attachment.id.clone());
                Some(json!({ "type": "text", "text": format!("[image: {label}]") }))
            }
        }
        _ => None,
    }
}

struct ToolAccum {
    index: u32,
    id: String,
    name: String,
    arguments: String,
}

#[derive(Default)]
struct Parser {
    line: Vec<u8>,
    next_index: u32,
    reasoning: Option<u32>,
    reasoning_text: String,
    text: Option<u32>,
    text_text: String,
    tools: BTreeMap<u64, ToolAccum>,
    tool_order: Vec<u64>,
    usage: Option<TokenUsage>,
    finish_reason: Option<String>,
    saw_done: bool,
    finished: bool,
}

impl Parser {
    fn feed(&mut self, bytes: &[u8]) -> Result<Vec<StreamChunk>, LlmError> {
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
        Ok(out)
    }

    fn process_line(&mut self, line: &str, out: &mut Vec<StreamChunk>) -> Result<(), LlmError> {
        let Some(data) = line.strip_prefix("data:") else {
            return Ok(());
        };
        let data = data.trim_start();
        if data.is_empty() {
            return Ok(());
        }
        if data == "[DONE]" {
            self.saw_done = true;
            return Ok(());
        }
        let value: Value = serde_json::from_str(data).map_err(|error| {
            LlmError::code(
                codes::PROVIDER_PROTOCOL,
                format!("invalid SSE JSON: {error}: {data}"),
            )
        })?;
        if let Some(error) = value.get("error") {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("provider stream error");
            return Err(LlmError::code(codes::PROVIDER_PROTOCOL, message));
        }
        if let Some(usage) = value.get("usage").filter(|value| !value.is_null()) {
            self.usage = Some(parse_usage(usage));
        }
        let Some(choice) = value
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|choices| choices.first())
        else {
            return Ok(());
        };
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish_reason = Some(reason.to_string());
        }
        let Some(delta) = choice.get("delta") else {
            return Ok(());
        };
        if let Some(reasoning) = delta
            .get("reasoning_content")
            .or_else(|| delta.get("reasoning"))
            .and_then(Value::as_str)
        {
            if !reasoning.is_empty() {
                let index = match self.reasoning {
                    Some(index) => index,
                    None => {
                        let index = self.alloc_index();
                        self.reasoning = Some(index);
                        out.push(StreamChunk::BlockStart {
                            index,
                            block_type: crate::llm::block_type::REASONING.into(),
                        });
                        index
                    }
                };
                self.reasoning_text.push_str(reasoning);
                out.push(StreamChunk::ReasoningDelta {
                    index,
                    text: reasoning.to_string(),
                });
            }
        }
        if let Some(text) = delta.get("content").and_then(Value::as_str) {
            if !text.is_empty() {
                let index = match self.text {
                    Some(index) => index,
                    None => {
                        let index = self.alloc_index();
                        self.text = Some(index);
                        out.push(StreamChunk::BlockStart {
                            index,
                            block_type: crate::llm::block_type::TEXT.into(),
                        });
                        index
                    }
                };
                self.text_text.push_str(text);
                out.push(StreamChunk::TextDelta {
                    index,
                    text: text.to_string(),
                });
            }
        }
        if let Some(tool_calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for tool_call in tool_calls {
                self.push_tool_delta(tool_call, out);
            }
        }
        Ok(())
    }

    fn push_tool_delta(&mut self, tool_call: &Value, out: &mut Vec<StreamChunk>) {
        let provider_index = tool_call
            .get("index")
            .and_then(Value::as_u64)
            .unwrap_or(self.tools.len() as u64);
        let incoming_id = tool_call.get("id").and_then(Value::as_str).unwrap_or("");
        let function = tool_call.get("function");
        let incoming_name = function
            .and_then(|function| function.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let arguments_delta = function
            .and_then(|function| function.get("arguments"))
            .and_then(Value::as_str)
            .unwrap_or("");

        let index = match self.tools.get(&provider_index) {
            Some(tool) => tool.index,
            None => {
                let index = self.alloc_index();
                self.tool_order.push(provider_index);
                out.push(StreamChunk::BlockStart {
                    index,
                    block_type: crate::llm::block_type::TOOL_CALL.into(),
                });
                index
            }
        };
        let entry = self
            .tools
            .entry(provider_index)
            .or_insert_with(|| ToolAccum {
                index,
                id: String::new(),
                name: String::new(),
                arguments: String::new(),
            });
        if !incoming_id.is_empty() {
            entry.id = incoming_id.to_string();
        }
        if !incoming_name.is_empty() {
            entry.name = incoming_name.to_string();
        }
        entry.arguments.push_str(arguments_delta);
        let name = if incoming_name.is_empty() {
            None
        } else {
            Some(incoming_name.to_string())
        };
        out.push(StreamChunk::ToolCallDelta {
            index: entry.index,
            id: entry.id.clone(),
            name,
            arguments_delta: arguments_delta.to_string(),
        });
    }

    fn alloc_index(&mut self) -> u32 {
        let index = self.next_index;
        self.next_index += 1;
        index
    }

    /// Close every open block, emit usage, then the terminal finish.
    fn finish(&mut self, out: &mut Vec<StreamChunk>, forced: Option<FinishReason>) {
        if self.finished {
            return;
        }
        self.finished = true;
        if let Some(index) = self.reasoning.take() {
            out.push(StreamChunk::BlockEnd {
                index,
                block: crate::llm::ContentBlock::Reasoning {
                    text: std::mem::take(&mut self.reasoning_text),
                },
            });
        }
        if let Some(index) = self.text.take() {
            out.push(StreamChunk::BlockEnd {
                index,
                block: crate::llm::ContentBlock::Text {
                    text: std::mem::take(&mut self.text_text),
                },
            });
        }
        for provider_index in std::mem::take(&mut self.tool_order) {
            if let Some(tool) = self.tools.remove(&provider_index) {
                out.push(StreamChunk::BlockEnd {
                    index: tool.index,
                    block: crate::llm::ContentBlock::ToolCall {
                        id: tool.id,
                        name: tool.name,
                        arguments: tool.arguments,
                    },
                });
            }
        }
        if let Some(usage) = self.usage.take() {
            out.push(StreamChunk::Usage { usage });
        }
        let reason = forced.unwrap_or_else(|| {
            if self.finish_reason.is_none() && !self.saw_done {
                FinishReason::Error {
                    failure: premature_eof_failure(),
                }
            } else {
                match self.finish_reason.as_deref() {
                    Some("tool_calls") => FinishReason::ToolCalls,
                    Some("length") => FinishReason::MaxTokens,
                    _ => FinishReason::Stop,
                }
            }
        });
        out.push(StreamChunk::Finish {
            reason,
            replay_state: None,
        });
    }
}

fn parse_usage(value: &Value) -> TokenUsage {
    let prompt = value
        .get("prompt_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cached = value
        .get("prompt_tokens_details")
        .and_then(|details| details.get("cached_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let completion = value
        .get("completion_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let reasoning = value
        .get("completion_tokens_details")
        .and_then(|details| details.get("reasoning_tokens"))
        .and_then(Value::as_u64);
    TokenUsage {
        input_tokens: prompt.saturating_sub(cached),
        output_tokens: completion,
        total_tokens: value.get("total_tokens").and_then(Value::as_u64),
        cache_read_tokens: if cached == 0 { None } else { Some(cached) },
        cache_write_tokens: None,
        reasoning_tokens: reasoning,
    }
}

struct OpenAiChunkStream {
    inner: Pin<Box<dyn Stream<Item = Result<Vec<u8>, reqwest::Error>> + Send>>,
    parser: Parser,
    queue: VecDeque<StreamChunk>,
    done: bool,
    cancel: CancellationWaker,
    idle: IdleWatch,
}

impl Stream for OpenAiChunkStream {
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
                let mut out = Vec::new();
                self.parser.finish(
                    &mut out,
                    Some(FinishReason::Aborted {
                        failure: crate::llm::LlmFailure::new(codes::ABORTED, "request aborted"),
                    }),
                );
                self.queue.extend(out);
                self.done = true;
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
                    let mut out = Vec::new();
                    self.parser.finish(&mut out, None);
                    self.queue.extend(out);
                    self.done = true;
                }
                Poll::Ready(Some(Err(error))) => {
                    let mut out = Vec::new();
                    self.parser.finish(
                        &mut out,
                        Some(FinishReason::Error {
                            failure: crate::llm::LlmFailure::new(
                                codes::TRANSPORT,
                                error.to_string(),
                            ),
                        }),
                    );
                    self.queue.extend(out);
                    self.done = true;
                }
                Poll::Ready(Some(Ok(bytes))) => {
                    self.idle.reset();
                    match self.parser.feed(&bytes) {
                        Ok(chunks) => {
                            self.queue.extend(chunks);
                            if self.parser.saw_done {
                                let mut out = Vec::new();
                                self.parser.finish(&mut out, None);
                                self.queue.extend(out);
                                self.done = true;
                            }
                        }
                        Err(error) => {
                            let mut out = Vec::new();
                            self.parser.finish(
                                &mut out,
                                Some(FinishReason::Error {
                                    failure: error.failure.clone(),
                                }),
                            );
                            self.queue.extend(out);
                            self.done = true;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunks_from(lines: &[&str]) -> Vec<StreamChunk> {
        let mut parser = Parser::default();
        let mut out = Vec::new();
        for line in lines {
            parser.process_line(line, &mut out).unwrap();
        }
        let mut tail = Vec::new();
        parser.finish(&mut tail, None);
        out.extend(tail);
        out
    }

    #[test]
    fn text_and_usage_are_assembled() {
        let chunks = chunks_from(&[
            r#"data: {"choices":[{"delta":{"content":"Hel"}}]}"#,
            r#"data: {"choices":[{"delta":{"content":"lo"}}]}"#,
            r#"data: {"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
            r#"data: {"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":2,"total_tokens":12,"prompt_tokens_details":{"cached_tokens":4}}}"#,
            "data: [DONE]",
        ]);
        assert!(matches!(
            chunks.first(),
            Some(StreamChunk::BlockStart { block_type, .. }) if block_type == "text"
        ));
        assert!(matches!(
            chunks.iter().find(|chunk| matches!(chunk, StreamChunk::BlockEnd { .. })),
            Some(StreamChunk::BlockEnd {
                block: crate::llm::ContentBlock::Text { text },
                ..
            }) if text == "Hello"
        ));
        let usage = chunks
            .iter()
            .find_map(|chunk| match chunk {
                StreamChunk::Usage { usage } => Some(usage.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(usage.input_tokens, 6);
        assert_eq!(usage.cache_read_tokens, Some(4));
        assert_eq!(usage.output_tokens, 2);
        assert!(matches!(
            chunks.last(),
            Some(StreamChunk::Finish {
                reason: FinishReason::Stop,
                ..
            })
        ));
    }

    #[test]
    fn clean_eof_without_terminal_marker_is_a_transport_error() {
        let chunks =
            chunks_from(&[r#"data: {"choices":[{"delta":{"reasoning_content":"think"}}]}"#]);
        assert!(matches!(
            chunks.last(),
            Some(StreamChunk::Finish {
                reason: FinishReason::Error { failure },
                ..
            }) if failure.code == codes::TRANSPORT
                && failure.message.contains("closed before end marker")
        ));
        // A finish_reason without [DONE] is still a terminal signal.
        let chunks = chunks_from(&[
            r#"data: {"choices":[{"delta":{"content":"hi"},"finish_reason":"stop"}]}"#,
        ]);
        assert!(matches!(
            chunks.last(),
            Some(StreamChunk::Finish {
                reason: FinishReason::Stop,
                ..
            })
        ));
    }

    #[test]
    fn deepseek_reasoning_content_streams_separately() {
        let chunks = chunks_from(&[
            r#"data: {"choices":[{"delta":{"reasoning_content":"think"}}]}"#,
            r#"data: {"choices":[{"delta":{"content":"answer"}}]}"#,
        ]);
        assert!(chunks.iter().any(|chunk| matches!(
            chunk,
            StreamChunk::ReasoningDelta { text, .. } if text == "think"
        )));
        assert!(chunks.iter().any(|chunk| matches!(
            chunk,
            StreamChunk::BlockEnd {
                block: crate::llm::ContentBlock::Reasoning { .. },
                ..
            }
        )));
    }

    #[test]
    fn tool_call_arguments_accumulate_into_one_block() {
        let chunks = chunks_from(&[
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"read","arguments":"{\"file"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"_path\":\"a\"}"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        ]);
        let block = chunks
            .iter()
            .find_map(|chunk| match chunk {
                StreamChunk::BlockEnd {
                    block:
                        crate::llm::ContentBlock::ToolCall {
                            id,
                            name,
                            arguments,
                        },
                    ..
                } => Some((id.clone(), name.clone(), arguments.clone())),
                _ => None,
            })
            .unwrap();
        assert_eq!(block.0, "call_1");
        assert_eq!(block.1, "read");
        assert_eq!(block.2, r#"{"file_path":"a"}"#);
        assert!(matches!(
            chunks.last(),
            Some(StreamChunk::Finish {
                reason: FinishReason::ToolCalls,
                ..
            })
        ));
    }

    #[test]
    fn opencode_route_carries_the_session_header() {
        let route = ProviderRoute {
            id: "opencode-go".into(),
            base_url: "https://opencode.ai/v1".into(),
            ..Default::default()
        };
        let mut options = GenerateOptions::new("opencode-go", "m");
        options.session_id = Some("s-1".into());
        assert_eq!(
            opencode_session_header(&route, &options).as_deref(),
            Some("s-1")
        );
        let route = ProviderRoute {
            id: "deepseek".into(),
            base_url: "https://api.deepseek.com/v1".into(),
            ..Default::default()
        };
        assert!(opencode_session_header(&route, &options).is_none());
    }

    fn reasoning_profile() -> ModelProfile {
        ModelProfile {
            supports_reasoning: true,
            ..Default::default()
        }
    }

    #[test]
    fn off_effort_is_omitted_without_an_explicit_toggle() {
        let mut options = GenerateOptions::new("deepseek", "deepseek-v4-flash");
        options.reasoning_effort = Some("off".into());
        let body = build_body(&options, &reasoning_profile());
        assert!(body.get("reasoning_effort").is_none());
        assert!(body.get("thinking").is_none());
    }

    #[test]
    fn explicit_off_on_official_deepseek_sends_thinking_disabled() {
        let mut options = GenerateOptions::new("deepseek", "deepseek-v4-flash");
        options.reasoning_policy = Some(crate::llm::ReasoningRequestPolicy {
            explicit: true,
            selected_id: Some("off".into()),
            wire: None,
            supports_explicit_toggle: true,
            ..Default::default()
        });
        let body = build_body(&options, &reasoning_profile());
        assert_eq!(body["thinking"]["type"], "disabled");
        assert!(body.get("reasoning_effort").is_none());
    }

    #[test]
    fn explicit_high_on_official_deepseek_enables_thinking() {
        let mut options = GenerateOptions::new("deepseek", "deepseek-v4-flash");
        options.reasoning_effort = Some("high".into());
        options.reasoning_policy = Some(crate::llm::ReasoningRequestPolicy {
            explicit: true,
            selected_id: Some("high".into()),
            wire: Some("high".into()),
            supports_explicit_toggle: true,
            ..Default::default()
        });
        let body = build_body(&options, &reasoning_profile());
        assert_eq!(body["thinking"]["type"], "enabled");
        assert_eq!(body["reasoning_effort"], "high");
    }

    #[test]
    fn gateway_deepseek_does_not_send_thinking_type() {
        let mut options = GenerateOptions::new("opencode-go", "deepseek-v4.1-flash");
        options.reasoning_effort = Some("high".into());
        options.reasoning_policy = Some(crate::llm::ReasoningRequestPolicy {
            explicit: true,
            selected_id: Some("high".into()),
            wire: Some("high".into()),
            supports_explicit_toggle: false,
            ..Default::default()
        });
        let body = build_body(&options, &reasoning_profile());
        assert!(body.get("thinking").is_none());
        assert_eq!(body["reasoning_effort"], "high");
    }

    fn jpeg_image(path: &str, data: &str) -> crate::llm::ContentBlock {
        crate::llm::ContentBlock::Image {
            attachment: crate::llm::AttachmentRef {
                id: "img".into(),
                media_type: Some("image/jpeg".into()),
                path: Some(path.into()),
                data: Some(data.into()),
                ..Default::default()
            },
            offloaded: None,
        }
    }

    #[test]
    fn tool_result_images_are_replayed_as_user_image_urls() {
        let mut options = GenerateOptions::new("openai", "gpt-4o");
        options.messages = vec![
            Message::user("这是什么"),
            Message::assistant(
                vec![crate::llm::ContentBlock::ToolCall {
                    id: "c1".into(),
                    name: "read_image".into(),
                    arguments: r#"{"file_path":"C:\\tmp\\panda.jpg"}"#.into(),
                }],
                "openai",
                "gpt-4o",
            ),
            Message::tool_result(
                "c1",
                vec![
                    crate::llm::ContentBlock::text(
                        "Read image C:\\tmp\\panda.jpg (image/jpeg, 12 bytes).",
                    ),
                    jpeg_image("C:\\tmp\\panda.jpg", "abc"),
                ],
                false,
            ),
        ];
        let body = build_body(&options, &ModelProfile::default());
        let messages = body["messages"].as_array().expect("messages");
        let tool = messages
            .iter()
            .find(|entry| entry["role"] == "tool")
            .expect("tool message");
        assert!(tool["content"].as_str().unwrap_or("").contains("panda.jpg"));
        let image = messages
            .iter()
            .find(|entry| {
                entry["role"] == "user"
                    && entry["content"]
                        .as_array()
                        .is_some_and(|parts| parts.iter().any(|part| part["type"] == "image_url"))
            })
            .expect("image user message");
        assert_eq!(
            image["content"][0]["image_url"]["url"],
            "data:image/jpeg;base64,abc"
        );
        // All tool results must precede the replayed pixels.
        let tool_index = messages
            .iter()
            .position(|entry| entry["role"] == "tool")
            .unwrap();
        let image_index = messages
            .iter()
            .position(|entry| {
                entry["role"] == "user"
                    && entry["content"]
                        .as_array()
                        .is_some_and(|parts| parts.iter().any(|part| part["type"] == "image_url"))
            })
            .unwrap();
        assert!(tool_index < image_index);
    }
}
