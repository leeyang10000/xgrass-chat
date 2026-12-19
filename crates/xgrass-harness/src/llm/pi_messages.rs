//! `pi-messages` adapter: pi's own `POST /messages` SSE protocol (Radius).

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde_json::{json, Map, Value};

use crate::llm::sse::{
    configured_stream_idle_timeout, post_json, premature_eof_failure, SseParser, SseStream,
};
use crate::llm::{
    codes, ContentBlock, FinishReason, GenerateOptions, LlmAdapter, LlmError, LlmStream, Message,
    ModelProfile, ProviderRoute, StreamChunk, TokenUsage,
};

/// Adapter for the pi-messages protocol.
#[derive(Default)]
pub struct PiMessagesAdapter;

#[async_trait]
impl LlmAdapter for PiMessagesAdapter {
    fn api(&self) -> &'static str {
        "pi-messages"
    }

    async fn stream(
        &self,
        route: &ProviderRoute,
        _profile: &ModelProfile,
        options: GenerateOptions,
    ) -> Result<LlmStream, LlmError> {
        let url = format!("{}/messages", route.base_url.trim_end_matches('/'));
        let body = build_body(&options, route);
        let mut headers = vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("accept".to_string(), "text/event-stream".to_string()),
        ];
        if !route.api_key.is_empty() {
            headers.push((
                "authorization".to_string(),
                format!("Bearer {}", crate::llm::sanitize_api_key(&route.api_key)),
            ));
        }
        for (name, value) in &route.headers {
            headers.push((name.clone(), value.clone()));
        }
        let idle_timeout = options
            .stream_idle_timeout
            .or_else(configured_stream_idle_timeout);
        let response = post_json(
            &url,
            &body,
            headers,
            &route.id,
            route.retry_mode.as_deref(),
            options.cancel.as_ref(),
        )
        .await?;
        Ok(Box::pin(
            SseStream::new(response, PiParser::default(), options.cancel)
                .with_idle_timeout(idle_timeout),
        ))
    }
}

fn build_body(options: &GenerateOptions, route: &ProviderRoute) -> Value {
    let now = chrono::Utc::now().timestamp_millis();
    let mut system_parts = Vec::new();
    let mut messages: Vec<Value> = Vec::new();
    let mut tool_names: BTreeMap<String, String> = BTreeMap::new();

    for message in &options.messages {
        match message {
            Message::System { content, .. } | Message::Developer { content, .. } => {
                let text = crate::llm::extract_text_content(content, "\n");
                if !text.is_empty() {
                    system_parts.push(text);
                }
            }
            Message::User { content, .. } => {
                messages.push(json!({
                    "role": "user",
                    "content": project_user_content(content),
                    "timestamp": now,
                }));
            }
            Message::Assistant { content, .. } => {
                let mut blocks = Vec::new();
                for block in content {
                    match block {
                        ContentBlock::Text { text } => {
                            blocks.push(json!({ "type": "text", "text": text }));
                        }
                        ContentBlock::Reasoning { text } => {
                            blocks.push(json!({ "type": "thinking", "thinking": text }));
                        }
                        ContentBlock::ToolCall {
                            id,
                            name,
                            arguments,
                        } => {
                            tool_names.insert(id.clone(), name.clone());
                            let arguments: Value =
                                serde_json::from_str(arguments).unwrap_or_else(|_| json!({}));
                            blocks.push(json!({
                                "type": "toolCall",
                                "id": id,
                                "name": name,
                                "arguments": arguments,
                            }));
                        }
                        _ => {}
                    }
                }
                messages.push(json!({
                    "role": "assistant",
                    "content": blocks,
                    "api": "pi-messages",
                    "provider": route.id,
                    "model": options.model,
                    "usage": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0, "totalTokens": 0 },
                    "stopReason": "stop",
                    "timestamp": now,
                }));
            }
            Message::Tool {
                content,
                tool_call_id,
                is_error,
                ..
            } => {
                let name = tool_names
                    .get(tool_call_id)
                    .cloned()
                    .unwrap_or_else(|| "tool".to_string());
                let mut result_content = Vec::new();
                let text = crate::llm::tool_result_text(content);
                if !text.is_empty() {
                    result_content.push(json!({ "type": "text", "text": text }));
                }
                for image in crate::llm::inline_images(content) {
                    result_content.push(json!({
                        "type": "image",
                        "data": image.data,
                        "mimeType": image.media_type,
                    }));
                }
                if result_content.is_empty() {
                    result_content.push(json!({ "type": "text", "text": "" }));
                }
                messages.push(json!({
                    "role": "toolResult",
                    "toolCallId": tool_call_id,
                    "toolName": name,
                    "content": result_content,
                    "isError": is_error,
                    "timestamp": now,
                }));
            }
        }
    }

    let mut context = Map::new();
    if let Some(system) = &options.system {
        if !system.is_empty() {
            system_parts.insert(0, system.clone());
        }
    }
    if !system_parts.is_empty() {
        context.insert("systemPrompt".into(), json!(system_parts.join("\n\n")));
    }
    context.insert("messages".into(), Value::Array(messages));
    if !options.tools.is_empty() {
        context.insert(
            "tools".into(),
            Value::Array(
                options
                    .tools
                    .iter()
                    .map(|tool| {
                        json!({
                            "name": tool.name,
                            "description": tool.description,
                            "parameters": tool.parameters,
                        })
                    })
                    .collect(),
            ),
        );
    }
    let mut wire_options = Map::new();
    if let Some(temperature) = options.temperature {
        wire_options.insert("temperature".into(), json!(temperature));
    }
    if let Some(max_tokens) = options.max_tokens {
        wire_options.insert("maxTokens".into(), json!(max_tokens));
    }
    if let Some(effort) = options.reasoning_effort.as_deref() {
        if !effort.is_empty() {
            wire_options.insert("reasoning".into(), json!(effort));
        }
    }
    if let Some(session) = &options.session_id {
        wire_options.insert("sessionId".into(), json!(session));
    }
    json!({
        "model": options.model,
        "context": Value::Object(context),
        "options": Value::Object(wire_options),
    })
}

fn project_user_content(content: &[ContentBlock]) -> Value {
    let only_text = content
        .iter()
        .all(|block| matches!(block, ContentBlock::Text { .. }));
    if only_text {
        return json!(crate::llm::extract_text_content(content, "\n"));
    }
    Value::Array(
        content
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Text { text } => Some(json!({ "type": "text", "text": text })),
                ContentBlock::Image { attachment, .. } => match &attachment.data {
                    Some(data) => Some(json!({
                        "type": "image",
                        "data": data,
                        "mimeType": attachment.media_type.clone().unwrap_or_else(|| "image/png".into()),
                    })),
                    None => Some(json!({
                        "type": "text",
                        "text": format!(
                            "[image: {}]",
                            attachment.path.clone().unwrap_or_else(|| attachment.id.clone())
                        ),
                    })),
                },
                _ => None,
            })
            .collect(),
    )
}

#[derive(Default)]
struct PiParser {
    blocks: BTreeMap<u32, Block>,
    order: Vec<u32>,
    usage: TokenUsage,
    has_usage: bool,
    finish_reason: Option<FinishReason>,
    saw_terminal: bool,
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

impl SseParser for PiParser {
    fn line(&mut self, data: &str, out: &mut Vec<StreamChunk>) -> Result<(), LlmError> {
        let value: Value = serde_json::from_str(data).map_err(|error| {
            LlmError::code(
                codes::PROVIDER_PROTOCOL,
                format!("invalid pi-messages SSE JSON: {error}"),
            )
        })?;
        let event = value.get("type").and_then(Value::as_str).unwrap_or("");
        let index = value
            .get("contentIndex")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        match event {
            "start" => {}
            "text_start" => {
                self.add_block(index, Block::Text(String::new()), out);
            }
            "text_delta" => {
                let delta = value
                    .get("delta")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if let Some(Block::Text(text)) = self.blocks.get_mut(&index) {
                    text.push_str(delta);
                }
                out.push(StreamChunk::TextDelta {
                    index,
                    text: delta.to_string(),
                });
            }
            "text_end" => {
                let text = value
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                self.end_block(index, Block::Text(text), out);
            }
            "thinking_start" => {
                self.add_block(index, Block::Reasoning(String::new()), out);
            }
            "thinking_delta" => {
                let delta = value
                    .get("delta")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if let Some(Block::Reasoning(text)) = self.blocks.get_mut(&index) {
                    text.push_str(delta);
                }
                out.push(StreamChunk::ReasoningDelta {
                    index,
                    text: delta.to_string(),
                });
            }
            "thinking_end" => {
                let text = value
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                self.end_block(index, Block::Reasoning(text), out);
            }
            "toolcall_start" => {
                let id = value
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let name = value
                    .get("toolName")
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
            "toolcall_delta" => {
                let delta = value
                    .get("delta")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if let Some(Block::Tool { id, arguments, .. }) = self.blocks.get_mut(&index) {
                    arguments.push_str(delta);
                    out.push(StreamChunk::ToolCallDelta {
                        index,
                        id: id.clone(),
                        name: None,
                        arguments_delta: delta.to_string(),
                    });
                }
            }
            "toolcall_end" => {
                let tool_call = value.get("toolCall").cloned().unwrap_or(Value::Null);
                let id = tool_call
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let name = tool_call
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let arguments = tool_call
                    .get("arguments")
                    .map(|value| serde_json::to_string(value).unwrap_or_else(|_| "{}".into()))
                    .unwrap_or_else(|| "{}".into());
                self.end_block(
                    index,
                    Block::Tool {
                        id,
                        name,
                        arguments,
                    },
                    out,
                );
            }
            "done" | "error" => {
                if let Some(usage) = value.get("usage") {
                    self.usage = TokenUsage {
                        input_tokens: usage.get("input").and_then(Value::as_u64).unwrap_or(0),
                        output_tokens: usage.get("output").and_then(Value::as_u64).unwrap_or(0),
                        total_tokens: usage.get("totalTokens").and_then(Value::as_u64),
                        cache_read_tokens: usage
                            .get("cacheRead")
                            .and_then(Value::as_u64)
                            .filter(|value| *value != 0),
                        cache_write_tokens: usage
                            .get("cacheWrite")
                            .and_then(Value::as_u64)
                            .filter(|value| *value != 0),
                        reasoning_tokens: usage.get("reasoning").and_then(Value::as_u64),
                    };
                    self.has_usage = true;
                }
                let reason = value
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("stop");
                self.finish_reason = Some(match reason {
                    "error" => FinishReason::Error {
                        failure: crate::llm::LlmFailure::new(
                            codes::PROVIDER_PROTOCOL,
                            value
                                .get("errorMessage")
                                .and_then(Value::as_str)
                                .unwrap_or("pi-messages error"),
                        ),
                    },
                    "aborted" => FinishReason::Aborted {
                        failure: crate::llm::LlmFailure::new(codes::ABORTED, "request aborted"),
                    },
                    "length" => FinishReason::MaxTokens,
                    "toolUse" | "tool_use" | "tool_calls" => FinishReason::ToolCalls,
                    _ => FinishReason::Stop,
                });
                self.saw_terminal = true;
            }
            _ => {}
        }
        Ok(())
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
            if !self.saw_terminal && self.finish_reason.is_none() {
                FinishReason::Error {
                    failure: premature_eof_failure(),
                }
            } else {
                self.finish_reason.clone().unwrap_or(FinishReason::Stop)
            }
        });
        out.push(StreamChunk::Finish {
            reason,
            replay_state: None,
        });
    }

    fn is_done(&self) -> bool {
        self.saw_terminal
    }

    fn has_terminal_signal(&self) -> bool {
        self.saw_terminal || self.finish_reason.is_some()
    }
}

impl PiParser {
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

    fn end_block(&mut self, index: u32, block: Block, out: &mut Vec<StreamChunk>) {
        self.blocks.remove(&index);
        if !self.order.contains(&index) {
            self.order.push(index);
        }
        out.push(StreamChunk::BlockEnd {
            index,
            block: to_content(block),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(lines: &[&str]) -> Vec<StreamChunk> {
        let mut parser = PiParser::default();
        let mut out = Vec::new();
        for line in lines {
            parser.line(line, &mut out).unwrap();
        }
        let mut tail = Vec::new();
        parser.finish(&mut tail, None);
        out.extend(tail);
        out
    }

    #[test]
    fn body_wraps_context_and_options() {
        let mut options = GenerateOptions::new("radius", "balanced");
        options.messages = vec![Message::system("prompt"), Message::user("hi")];
        options.max_tokens = Some(100);
        options.reasoning_effort = Some("high".into());
        let route = ProviderRoute {
            id: "radius".into(),
            ..Default::default()
        };
        let body = build_body(&options, &route);
        assert_eq!(body["model"], "balanced");
        assert_eq!(body["context"]["systemPrompt"], "prompt");
        assert_eq!(body["context"]["messages"][0]["role"], "user");
        assert_eq!(body["options"]["maxTokens"], 100);
        assert_eq!(body["options"]["reasoning"], "high");
    }

    #[test]
    fn clean_eof_before_done_is_a_transport_error() {
        let chunks = parse(&[
            r#"{"type":"thinking_start","contentIndex":0}"#,
            r#"{"type":"thinking_delta","contentIndex":0,"delta":"plan"}"#,
        ]);
        assert!(matches!(
            chunks.last(),
            Some(StreamChunk::Finish {
                reason: FinishReason::Error { failure },
                ..
            }) if failure.code == codes::TRANSPORT
                && failure.message.contains("closed before end marker")
        ));
        let chunks = parse(&[
            r#"{"type":"text_start","contentIndex":0}"#,
            r#"{"type":"text_delta","contentIndex":0,"delta":"hi"}"#,
            r#"{"type":"done","reason":"stop"}"#,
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
    fn pi_events_assemble_text_reasoning_tools_and_usage() {
        let chunks = parse(&[
            r#"{"type":"start"}"#,
            r#"{"type":"thinking_start","contentIndex":0}"#,
            r#"{"type":"thinking_delta","contentIndex":0,"delta":"plan"}"#,
            r#"{"type":"thinking_end","contentIndex":0,"content":"plan"}"#,
            r#"{"type":"text_start","contentIndex":1}"#,
            r#"{"type":"text_delta","contentIndex":1,"delta":"hi"}"#,
            r#"{"type":"text_end","contentIndex":1,"content":"hi"}"#,
            r#"{"type":"toolcall_start","contentIndex":2,"id":"c1","toolName":"read"}"#,
            r#"{"type":"toolcall_delta","contentIndex":2,"delta":"{\"file_path\":\"a\"}"}"#,
            r#"{"type":"toolcall_end","contentIndex":2,"toolCall":{"id":"c1","name":"read","arguments":{"file_path":"a"}}}"#,
            r#"{"type":"done","reason":"toolUse","usage":{"input":10,"output":3,"cacheRead":4,"cacheWrite":0,"totalTokens":17}}"#,
        ]);
        assert!(chunks
            .iter()
            .any(|chunk| matches!(chunk, StreamChunk::TextDelta { text, .. } if text == "hi")));
        assert!(chunks.iter().any(|chunk| matches!(
            chunk,
            StreamChunk::BlockEnd {
                block: ContentBlock::ToolCall { id, name, arguments },
                ..
            } if id == "c1" && name == "read" && arguments == r#"{"file_path":"a"}"#
        )));
        assert!(matches!(
            chunks.last(),
            Some(StreamChunk::Finish {
                reason: FinishReason::ToolCalls,
                ..
            })
        ));
        let usage = chunks
            .iter()
            .find_map(|chunk| match chunk {
                StreamChunk::Usage { usage } => Some(usage),
                _ => None,
            })
            .unwrap();
        assert_eq!(usage.input_tokens, 10);
        assert_eq!(usage.cache_read_tokens, Some(4));
    }
}
