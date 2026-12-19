//! `bedrock-converse-stream` adapter: AWS Converse streaming over an AWS event stream.

use std::collections::{BTreeMap, VecDeque};
use std::pin::Pin;
use std::task::{Context, Poll};

use async_trait::async_trait;
use futures::Stream;
use serde_json::{json, Map, Value};

use crate::llm::sse::{
    configured_stream_idle_timeout, premature_eof_failure, send_with_retry, CancellationWaker,
    IdleWatch,
};
use crate::llm::{
    codes, ContentBlock, FinishReason, GenerateOptions, LlmAdapter, LlmError, LlmStream, Message,
    ModelProfile, ProviderRoute, StreamChunk, TokenUsage,
};

/// Adapter for Amazon Bedrock's ConverseStream protocol.
#[derive(Default)]
pub struct BedrockConverseAdapter;

#[async_trait]
impl LlmAdapter for BedrockConverseAdapter {
    fn api(&self) -> &'static str {
        "bedrock-converse-stream"
    }

    async fn stream(
        &self,
        route: &ProviderRoute,
        profile: &ModelProfile,
        options: GenerateOptions,
    ) -> Result<LlmStream, LlmError> {
        if route.api_key.is_empty() {
            return Err(LlmError::code(
                codes::INVALID_REQUEST,
                "bedrock requires a bearer token (AWS_BEARER_TOKEN_BEDROCK) in the provider api key",
            ));
        }
        let base = route.base_url.trim_end_matches('/');
        let url = format!("{base}/model/{}/converse-stream", options.model);
        let body = build_body(&options, profile);
        let client = crate::http::client().map_err(|error| {
            LlmError::code(
                codes::INVALID_REQUEST,
                format!("provider \"{}\": {error}", route.id),
            )
        })?;
        let mut request = client
            .post(&url)
            .header("content-type", "application/json")
            .header("accept", "application/vnd.amazon.eventstream")
            .header(
                "authorization",
                format!("Bearer {}", crate::llm::sanitize_api_key(&route.api_key)),
            )
            .json(&body);
        for (name, value) in &route.headers {
            request = request.header(name.as_str(), value.as_str());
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
        use futures::StreamExt;
        let inner = response
            .bytes_stream()
            .map(|item| item.map(|bytes| bytes.to_vec()))
            .boxed();
        Ok(Box::pin(BedrockStream {
            inner,
            parser: BedrockParser::default(),
            buffer: Vec::new(),
            queue: VecDeque::new(),
            done: false,
            cancel: CancellationWaker::new(options.cancel),
            idle: IdleWatch::new(idle_timeout),
        }))
    }
}

fn build_body(options: &GenerateOptions, profile: &ModelProfile) -> Value {
    let mut system_parts = Vec::new();
    let mut messages: Vec<Value> = Vec::new();
    for message in &options.messages {
        match message {
            Message::System { content, .. } | Message::Developer { content, .. } => {
                let text = crate::llm::extract_text_content(content, "\n");
                if !text.is_empty() {
                    system_parts.push(json!({ "text": text }));
                }
            }
            Message::User { content, .. } => {
                push_message(&mut messages, "user", project_user_content(content));
            }
            Message::Assistant { content, .. } => {
                let mut blocks = Vec::new();
                for block in content {
                    match block {
                        ContentBlock::Text { text } => blocks.push(json!({ "text": text })),
                        ContentBlock::ToolCall {
                            id,
                            name,
                            arguments,
                        } => {
                            let input: Value =
                                serde_json::from_str(arguments).unwrap_or_else(|_| json!({}));
                            blocks.push(json!({
                                "toolUse": {
                                    "toolUseId": id,
                                    "name": name,
                                    "input": input
                                }
                            }));
                        }
                        _ => {}
                    }
                }
                push_message(&mut messages, "assistant", blocks);
            }
            Message::Tool {
                content,
                tool_call_id,
                is_error,
                ..
            } => {
                let mut result_content = Vec::new();
                let text = crate::llm::tool_result_text(content);
                if !text.is_empty() {
                    result_content.push(json!({ "text": text }));
                }
                for image in crate::llm::inline_images(content) {
                    let format = match image.media_type.as_str() {
                        "image/jpeg" => "jpeg",
                        "image/gif" => "gif",
                        "image/webp" => "webp",
                        _ => "png",
                    };
                    result_content.push(json!({
                        "image": { "format": format, "source": { "bytes": image.data } }
                    }));
                }
                if result_content.is_empty() {
                    result_content.push(json!({ "text": "" }));
                }
                let mut entry = json!({
                    "toolResult": {
                        "toolUseId": tool_call_id,
                        "content": result_content,
                    }
                });
                if *is_error {
                    entry["toolResult"]["status"] = json!("error");
                }
                push_message(&mut messages, "user", vec![entry]);
            }
        }
    }
    if let Some(system) = &options.system {
        if !system.is_empty() {
            system_parts.insert(0, json!({ "text": system }));
        }
    }
    let mut body = Map::new();
    body.insert("messages".into(), Value::Array(messages));
    if !system_parts.is_empty() {
        body.insert("system".into(), Value::Array(system_parts));
    }
    if !options.tools.is_empty() {
        body.insert(
            "toolConfig".into(),
            json!({
                "tools": options.tools.iter().map(|tool| json!({
                    "toolSpec": {
                        "name": tool.name,
                        "description": tool.description,
                        "inputSchema": { "json": tool.parameters }
                    }
                })).collect::<Vec<_>>()
            }),
        );
    }
    let mut inference = Map::new();
    if let Some(max_tokens) = options.max_tokens.or(profile.max_tokens) {
        inference.insert("maxTokens".into(), json!(max_tokens));
    }
    if let Some(temperature) = options.temperature {
        inference.insert("temperature".into(), json!(temperature));
    }
    if !options.stop.is_empty() {
        inference.insert("stopSequences".into(), json!(options.stop));
    }
    body.insert("inferenceConfig".into(), Value::Object(inference));
    if profile.supports_reasoning {
        if let Some(effort) = options.reasoning_effort.as_deref() {
            if !matches!(effort, "" | "off" | "none") {
                if let Some(fields) = reasoning_fields(&profile.id, effort) {
                    body.insert("additionalModelRequestFields".into(), fields);
                }
            }
        }
    }
    Value::Object(body)
}

/// Converse reasoning fields, mirroring pi-ai's `bedrock-converse-stream`.
///
/// Anthropic Claude takes thinking controls, OpenAI GPT takes a nested effort,
/// gpt-oss takes a flat one, and the remaining reasoning families take a flat
/// `reasoning_effort` too. Nova and Grok declare no effort field pi-ai knows, so
/// they send nothing rather than a guess.
fn reasoning_fields(model_id: &str, effort: &str) -> Option<Value> {
    let id = model_id.to_ascii_lowercase();
    let candidates = [id.clone(), id.replace(&[' ', '_', '.', ':'][..], "-")];
    let has = |needle: &str| {
        candidates
            .iter()
            .any(|candidate| candidate.contains(needle))
    };
    if has("gpt-oss") {
        return Some(json!({ "reasoning_effort": gpt_oss_effort(effort) }));
    }
    if has("gpt-") {
        return Some(json!({ "reasoning": { "effort": gpt_effort(effort) } }));
    }
    if has("claude") || has("anthropic.") {
        if adaptive_thinking(&has) {
            let native_xhigh = has("opus-4-7")
                || has("opus-4-8")
                || has("opus-5")
                || has("sonnet-5")
                || has("haiku-5")
                || has("fable-5");
            let mapped = if effort == "xhigh" && native_xhigh {
                "xhigh"
            } else {
                match effort {
                    "minimal" | "low" => "low",
                    "medium" => "medium",
                    _ => "high",
                }
            };
            return Some(json!({
                "thinking": { "type": "adaptive" },
                "output_config": { "effort": mapped },
            }));
        }
        let budget = match effort {
            "minimal" => 1024,
            "low" => 2048,
            "medium" => 8192,
            _ => 16384,
        };
        return Some(json!({
            "thinking": { "type": "enabled", "budget_tokens": budget },
        }));
    }
    if has("nova") || has("grok") {
        // No effort field documented for Converse on these families.
        return None;
    }
    Some(json!({ "reasoning_effort": effort }))
}

fn adaptive_thinking(has: &impl Fn(&str) -> bool) -> bool {
    has("opus-4-6")
        || has("opus-4-7")
        || has("opus-4-8")
        || has("opus-5")
        || has("sonnet-4-6")
        || has("sonnet-5")
        || has("haiku-5")
        || has("fable-5")
}

fn gpt_effort(effort: &str) -> &str {
    match effort {
        "minimal" | "low" => "low",
        "medium" => "medium",
        "high" => "high",
        "xhigh" => "xhigh",
        "max" => "max",
        _ => "high",
    }
}

fn gpt_oss_effort(effort: &str) -> &str {
    match effort {
        "minimal" | "low" => "low",
        "medium" => "medium",
        _ => "high",
    }
}

fn push_message(messages: &mut Vec<Value>, role: &str, content: Vec<Value>) {
    if content.is_empty() {
        return;
    }
    if let Some(last) = messages.last_mut() {
        if last["role"] == role {
            if let Some(blocks) = last["content"].as_array_mut() {
                blocks.extend(content);
            }
            return;
        }
    }
    messages.push(json!({ "role": role, "content": content }));
}

fn project_user_content(content: &[ContentBlock]) -> Vec<Value> {
    content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } => Some(json!({ "text": text })),
            ContentBlock::Image { attachment, .. } => match &attachment.data {
                Some(data) => {
                    let format = match attachment.media_type.as_deref() {
                        Some("image/jpeg") => "jpeg",
                        Some("image/gif") => "gif",
                        Some("image/webp") => "webp",
                        _ => "png",
                    };
                    Some(json!({
                        "image": { "format": format, "source": { "bytes": data } }
                    }))
                }
                None => Some(json!({
                    "text": format!(
                        "[image: {}]",
                        attachment
                            .path
                            .clone()
                            .unwrap_or_else(|| attachment.id.clone())
                    )
                })),
            },
            _ => None,
        })
        .collect()
}

#[derive(Default)]
struct BedrockParser {
    blocks: BTreeMap<u32, Block>,
    order: Vec<u32>,
    usage: TokenUsage,
    has_usage: bool,
    finish_reason: Option<String>,
    saw_stop: bool,
    finished: bool,
}

enum Block {
    Text(String),
    Reasoning(String),
    Tool {
        id: String,
        name: String,
        arguments: String,
    },
}

impl BedrockParser {
    fn event(
        &mut self,
        event_type: &str,
        payload: &Value,
        out: &mut Vec<StreamChunk>,
    ) -> Result<(), LlmError> {
        match event_type {
            "contentBlockStart" => {
                let index = payload
                    .get("contentBlockIndex")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as u32;
                let start = payload.get("start").cloned().unwrap_or(Value::Null);
                if let Some(tool_use) = start.get("toolUse") {
                    let id = tool_use
                        .get("toolUseId")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let name = tool_use
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    self.add_block(
                        index,
                        Block::Tool {
                            id: id.clone(),
                            name: name.clone(),
                            arguments: String::new(),
                        },
                        out,
                    );
                    out.push(StreamChunk::ToolCallDelta {
                        index,
                        id,
                        name: Some(name),
                        arguments_delta: String::new(),
                    });
                }
            }
            "contentBlockDelta" => {
                let index = payload
                    .get("contentBlockIndex")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as u32;
                let delta = payload.get("delta").cloned().unwrap_or(Value::Null);
                if let Some(text) = delta.get("text").and_then(Value::as_str) {
                    if !self.blocks.contains_key(&index) {
                        self.add_block(index, Block::Text(String::new()), out);
                    }
                    if let Some(Block::Text(current)) = self.blocks.get_mut(&index) {
                        current.push_str(text);
                    }
                    out.push(StreamChunk::TextDelta {
                        index,
                        text: text.to_string(),
                    });
                } else if let Some(text) = delta
                    .get("reasoningContent")
                    .and_then(|value| value.get("text"))
                    .and_then(Value::as_str)
                {
                    if !self.blocks.contains_key(&index) {
                        self.add_block(index, Block::Reasoning(String::new()), out);
                    }
                    if let Some(Block::Reasoning(current)) = self.blocks.get_mut(&index) {
                        current.push_str(text);
                    }
                    out.push(StreamChunk::ReasoningDelta {
                        index,
                        text: text.to_string(),
                    });
                } else if let Some(tool_use) = delta.get("toolUse") {
                    if let Some(input) = tool_use.get("input").and_then(Value::as_str) {
                        if let Some(Block::Tool { id, arguments, .. }) = self.blocks.get_mut(&index)
                        {
                            arguments.push_str(input);
                            out.push(StreamChunk::ToolCallDelta {
                                index,
                                id: id.clone(),
                                name: None,
                                arguments_delta: input.to_string(),
                            });
                        }
                    }
                }
            }
            "contentBlockStop" => {
                let index = payload
                    .get("contentBlockIndex")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as u32;
                if let Some(block) = self.blocks.remove(&index) {
                    out.push(StreamChunk::BlockEnd {
                        index,
                        block: to_content(block),
                    });
                }
            }
            "messageStop" => {
                if let Some(reason) = payload.get("stopReason").and_then(Value::as_str) {
                    self.finish_reason = Some(reason.to_string());
                }
                self.saw_stop = true;
            }
            "metadata" => {
                if let Some(usage) = payload.get("usage") {
                    let input = usage
                        .get("inputTokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let output = usage
                        .get("outputTokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let cache_read = usage
                        .get("cacheReadInputTokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let cache_write = usage
                        .get("cacheWriteInputTokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    self.usage = TokenUsage {
                        input_tokens: input,
                        output_tokens: output,
                        total_tokens: usage.get("totalTokens").and_then(Value::as_u64),
                        cache_read_tokens: (cache_read != 0).then_some(cache_read),
                        cache_write_tokens: (cache_write != 0).then_some(cache_write),
                        reasoning_tokens: None,
                    };
                    self.has_usage = true;
                }
            }
            "internalServerException"
            | "validationException"
            | "throttlingException"
            | "modelStreamErrorException" => {
                let message = payload
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("Bedrock stream error");
                return Err(LlmError::code(codes::PROVIDER_PROTOCOL, message));
            }
            _ => {}
        }
        Ok(())
    }

    fn add_block(&mut self, index: u32, block: Block, out: &mut Vec<StreamChunk>) {
        if self.blocks.contains_key(&index) {
            return;
        }
        let block_type = match &block {
            Block::Text(_) => crate::llm::block_type::TEXT,
            Block::Reasoning(_) => crate::llm::block_type::REASONING,
            Block::Tool { .. } => crate::llm::block_type::TOOL_CALL,
        };
        out.push(StreamChunk::BlockStart {
            index,
            block_type: block_type.into(),
        });
        if !self.order.contains(&index) {
            self.order.push(index);
        }
        self.blocks.insert(index, block);
    }

    fn finish(&mut self, out: &mut Vec<StreamChunk>, forced: Option<FinishReason>) {
        if self.finished {
            return;
        }
        self.finished = true;
        let order = std::mem::take(&mut self.order);
        for index in order {
            if let Some(block) = self.blocks.remove(&index) {
                out.push(StreamChunk::BlockEnd {
                    index,
                    block: to_content(block),
                });
            }
        }
        if self.has_usage {
            out.push(StreamChunk::Usage {
                usage: self.usage.clone(),
            });
        }
        let reason = forced.unwrap_or_else(|| {
            if !self.saw_stop {
                FinishReason::Error {
                    failure: premature_eof_failure(),
                }
            } else {
                match self.finish_reason.as_deref() {
                    Some("tool_use") => FinishReason::ToolCalls,
                    Some("max_tokens") => FinishReason::MaxTokens,
                    Some("content_filtered") | Some("guardrail_intervened") => FinishReason::Stop,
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

fn to_content(block: Block) -> ContentBlock {
    match block {
        Block::Text(text) => ContentBlock::Text { text },
        Block::Reasoning(text) => ContentBlock::Reasoning { text },
        Block::Tool {
            id,
            name,
            arguments,
        } => ContentBlock::ToolCall {
            id,
            name,
            arguments,
        },
    }
}

struct BedrockStream {
    inner: Pin<Box<dyn Stream<Item = Result<Vec<u8>, reqwest::Error>> + Send>>,
    parser: BedrockParser,
    buffer: Vec<u8>,
    queue: VecDeque<StreamChunk>,
    done: bool,
    cancel: CancellationWaker,
    idle: IdleWatch,
}

impl BedrockStream {
    fn feed(&mut self) -> Result<(), LlmError> {
        let mut out = Vec::new();
        loop {
            if self.buffer.len() < 4 {
                break;
            }
            let total = u32::from_be_bytes(self.buffer[0..4].try_into().unwrap()) as usize;
            if total < 16 {
                return Err(LlmError::code(
                    codes::PROVIDER_PROTOCOL,
                    "invalid AWS event-stream frame length",
                ));
            }
            if self.buffer.len() < total {
                break;
            }
            let frame = self.buffer.drain(0..total).collect::<Vec<u8>>();
            let headers_len = u32::from_be_bytes(frame[4..8].try_into().unwrap()) as usize;
            let headers_end = 12 + headers_len;
            if headers_end + 4 > frame.len() {
                return Err(LlmError::code(
                    codes::PROVIDER_PROTOCOL,
                    "invalid AWS event-stream frame headers",
                ));
            }
            let headers = &frame[12..headers_end];
            let payload = &frame[headers_end..frame.len() - 4];
            let event_type = parse_event_type(headers).unwrap_or_default();
            let value: Value = if payload.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(payload).map_err(|error| {
                    LlmError::code(
                        codes::PROVIDER_PROTOCOL,
                        format!("invalid Bedrock event payload: {error}"),
                    )
                })?
            };
            self.parser.event(&event_type, &value, &mut out)?;
            if self.parser.saw_stop {
                break;
            }
        }
        self.queue.extend(out);
        Ok(())
    }
}

fn parse_event_type(headers: &[u8]) -> Option<String> {
    let mut offset = 0usize;
    while offset < headers.len() {
        if offset >= headers.len() {
            return None;
        }
        let name_len = headers[offset] as usize;
        offset += 1;
        if offset + name_len + 1 > headers.len() {
            return None;
        }
        let name = std::str::from_utf8(&headers[offset..offset + name_len]).ok()?;
        offset += name_len;
        let value_type = headers[offset];
        offset += 1;
        if offset + 2 > headers.len() {
            return None;
        }
        let value_len = u16::from_be_bytes([headers[offset], headers[offset + 1]]) as usize;
        offset += 2;
        if offset + value_len > headers.len() {
            return None;
        }
        if name == ":event-type" && value_type == 7 {
            return std::str::from_utf8(&headers[offset..offset + value_len])
                .ok()
                .map(str::to_owned);
        }
        offset += value_len;
    }
    None
}

impl Stream for BedrockStream {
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
                    self.buffer.extend_from_slice(&bytes);
                    if let Err(error) = self.feed() {
                        let mut out = Vec::new();
                        self.parser.finish(
                            &mut out,
                            Some(FinishReason::Error {
                                failure: error.failure.clone(),
                            }),
                        );
                        self.queue.extend(out);
                        self.done = true;
                    } else if self.parser.saw_stop {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_eof_before_message_stop_is_a_transport_error() {
        let mut parser = BedrockParser::default();
        let mut out = Vec::new();
        parser.finish(&mut out, None);
        assert!(matches!(
            out.last(),
            Some(StreamChunk::Finish {
                reason: FinishReason::Error { failure },
                ..
            }) if failure.code == codes::TRANSPORT
                && failure.message.contains("closed before end marker")
        ));
        let mut parser = BedrockParser::default();
        let mut out = Vec::new();
        parser
            .event(
                "messageStop",
                &json!({ "stopReason": "end_turn" }),
                &mut out,
            )
            .unwrap();
        parser.finish(&mut out, None);
        assert!(matches!(
            out.last(),
            Some(StreamChunk::Finish {
                reason: FinishReason::Stop,
                ..
            })
        ));
    }

    #[test]
    fn body_uses_converse_content_blocks() {
        let mut options = GenerateOptions::new("bedrock", "anthropic.claude");
        options.messages = vec![
            Message::system("prompt"),
            Message::user("hi"),
            Message::assistant(
                vec![ContentBlock::ToolCall {
                    id: "c1".into(),
                    name: "read".into(),
                    arguments: r#"{"file_path":"a"}"#.into(),
                }],
                "bedrock",
                "anthropic.claude",
            ),
            Message::tool_result("c1", vec![ContentBlock::text("ok")], true),
        ];
        options.tools = vec![crate::llm::ToolSchema::new(
            "read",
            "d",
            json!({ "type": "object" }),
        )];
        let body = build_body(
            &options,
            &ModelProfile {
                max_tokens: Some(100),
                ..Default::default()
            },
        );
        assert_eq!(body["system"][0]["text"], "prompt");
        assert_eq!(body["messages"][1]["content"][0]["toolUse"]["name"], "read");
        assert_eq!(
            body["messages"][2]["content"][0]["toolResult"]["status"],
            "error"
        );
        assert_eq!(
            body["toolConfig"]["tools"][0]["toolSpec"]["inputSchema"]["json"]["type"],
            "object"
        );
        assert_eq!(body["inferenceConfig"]["maxTokens"], 100);
    }

    #[test]
    fn event_types_are_read_from_binary_headers() {
        let mut headers = Vec::new();
        let name = b":event-type";
        headers.push(name.len() as u8);
        headers.extend_from_slice(name);
        headers.push(7);
        let value = b"contentBlockDelta";
        headers.extend_from_slice(&(value.len() as u16).to_be_bytes());
        headers.extend_from_slice(value);
        assert_eq!(
            parse_event_type(&headers).as_deref(),
            Some("contentBlockDelta")
        );
    }

    #[test]
    fn reasoning_fields_follow_the_model_family() {
        // Anthropic Claude 4.6+ adapts instead of budgeting.
        assert_eq!(
            reasoning_fields("anthropic.claude-opus-4-6-v1", "high").unwrap(),
            json!({
                "thinking": { "type": "adaptive" },
                "output_config": { "effort": "high" },
            })
        );
        // Older Claude budgets its thinking.
        assert_eq!(
            reasoning_fields("anthropic.claude-sonnet-4-5", "medium").unwrap(),
            json!({ "thinking": { "type": "enabled", "budget_tokens": 8192 } })
        );
        // GPT takes a nested effort; gpt-oss takes a flat one.
        assert_eq!(
            reasoning_fields("openai.gpt-5.6-luna", "max").unwrap(),
            json!({ "reasoning": { "effort": "max" } })
        );
        assert_eq!(
            reasoning_fields("openai.gpt-oss-120b", "max").unwrap(),
            json!({ "reasoning_effort": "high" })
        );
        // Other families take a flat effort; Nova and Grok send nothing.
        assert_eq!(
            reasoning_fields("moonshotai.kimi-k3", "high").unwrap(),
            json!({ "reasoning_effort": "high" })
        );
        assert!(reasoning_fields("amazon.nova-2-lite-v1:0", "high").is_none());
        assert!(reasoning_fields("xai.grok-4.6", "high").is_none());
    }
}
