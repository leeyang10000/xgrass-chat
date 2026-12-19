//! `anthropic-messages` adapter (Anthropic Messages API SSE).

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde_json::{json, Map, Value};

use crate::llm::sse::{
    configured_stream_idle_timeout, post_json, premature_eof_failure, stop_reason, SseParser,
    SseStream,
};
use crate::llm::{
    codes, ContentBlock, FinishReason, GenerateOptions, LlmAdapter, LlmError, LlmStream, Message,
    ModelProfile, ProviderRoute, StreamChunk, TokenUsage,
};

/// Adapter for Anthropic's Messages API.
#[derive(Default)]
pub struct AnthropicMessagesAdapter;

#[async_trait]
impl LlmAdapter for AnthropicMessagesAdapter {
    fn api(&self) -> &'static str {
        "anthropic-messages"
    }

    async fn stream(
        &self,
        route: &ProviderRoute,
        profile: &ModelProfile,
        options: GenerateOptions,
    ) -> Result<LlmStream, LlmError> {
        let base = route.base_url.trim_end_matches('/');
        let url = if base.ends_with("/v1") {
            format!("{base}/messages")
        } else {
            format!("{base}/v1/messages")
        };
        let body = build_body(&options, profile);
        let mut headers = vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("accept".to_string(), "text/event-stream".to_string()),
            ("anthropic-version".to_string(), "2023-06-01".to_string()),
        ];
        if !route.api_key.is_empty() {
            headers.push((
                "x-api-key".to_string(),
                crate::llm::sanitize_api_key(&route.api_key),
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
            SseStream::new(response, AnthropicParser::default(), options.cancel)
                .with_idle_timeout(idle_timeout),
        ))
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
                    system_parts.push(text);
                }
            }
            Message::User { content, .. } => {
                push_message(&mut messages, "user", project_user_content(content));
            }
            Message::Assistant { content, .. } => {
                push_message(
                    &mut messages,
                    "assistant",
                    project_assistant_content(content),
                );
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
                    result_content.push(json!({ "type": "text", "text": text }));
                }
                for image in crate::llm::inline_images(content) {
                    result_content.push(json!({
                        "type": "image",
                        "source": {
                            "type": "base64",
                            "media_type": image.media_type,
                            "data": image.data,
                        }
                    }));
                }
                if result_content.is_empty() {
                    result_content.push(json!({ "type": "text", "text": "" }));
                }
                let mut block = json!({
                    "type": "tool_result",
                    "tool_use_id": tool_call_id,
                    "content": result_content,
                });
                if *is_error {
                    block["is_error"] = json!(true);
                }
                push_message(&mut messages, "user", vec![block]);
            }
        }
    }
    if let Some(system) = &options.system {
        if !system.is_empty() {
            system_parts.insert(0, system.clone());
        }
    }

    let requested = options.max_tokens.or(profile.max_tokens).unwrap_or(8192);
    let effort = options.reasoning_effort.as_deref().unwrap_or("off");
    let thinking_enabled = profile.supports_reasoning && !matches!(effort, "" | "off" | "none");
    let budget = reasoning_budget(effort);
    let max_tokens = if thinking_enabled {
        requested.max(budget + 1024)
    } else {
        requested
    };

    let mut body = Map::new();
    body.insert("model".into(), json!(options.model));
    body.insert("max_tokens".into(), json!(max_tokens));
    body.insert("stream".into(), json!(true));
    if !system_parts.is_empty() {
        body.insert("system".into(), json!(system_parts.join("\n\n")));
    }
    body.insert("messages".into(), Value::Array(messages));
    if !options.tools.is_empty() {
        body.insert(
            "tools".into(),
            Value::Array(
                options
                    .tools
                    .iter()
                    .map(|tool| {
                        json!({
                            "name": tool.name,
                            "description": tool.description,
                            "input_schema": tool.parameters,
                        })
                    })
                    .collect(),
            ),
        );
    }
    if let Some(temperature) = options.temperature {
        body.insert("temperature".into(), json!(temperature));
    }
    if !options.stop.is_empty() {
        body.insert("stop_sequences".into(), json!(options.stop));
    }
    if thinking_enabled {
        body.insert(
            "thinking".into(),
            json!({ "type": "enabled", "budget_tokens": budget }),
        );
    }
    Value::Object(body)
}

fn reasoning_budget(effort: &str) -> u64 {
    match effort {
        "minimal" => 1024,
        "low" => 2048,
        "medium" => 4096,
        "high" => 8192,
        "xhigh" | "x-high" => 16384,
        "max" => 32768,
        _ => 4096,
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
            ContentBlock::Text { text } => Some(json!({ "type": "text", "text": text })),
            ContentBlock::Image { attachment, .. } => match &attachment.data {
                Some(data) => Some(json!({
                    "type": "image",
                    "source": {
                        "type": "base64",
                        "media_type": attachment.media_type.clone().unwrap_or_else(|| "image/png".into()),
                        "data": data,
                    }
                })),
                None => Some(json!({
                    "type": "text",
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

fn project_assistant_content(content: &[ContentBlock]) -> Vec<Value> {
    content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } => Some(json!({ "type": "text", "text": text })),
            ContentBlock::ToolCall {
                id,
                name,
                arguments,
            } => {
                let input: Value = serde_json::from_str(arguments).unwrap_or_else(|_| json!({}));
                Some(json!({
                    "type": "tool_use",
                    "id": id,
                    "name": name,
                    "input": input,
                }))
            }
            _ => None,
        })
        .collect()
}

#[derive(Default)]
struct AnthropicParser {
    blocks: BTreeMap<u32, Block>,
    order: Vec<u32>,
    usage: TokenUsage,
    has_usage: bool,
    finish_reason: Option<String>,
    finished: bool,
    saw_message_stop: bool,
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

impl SseParser for AnthropicParser {
    fn line(&mut self, data: &str, out: &mut Vec<StreamChunk>) -> Result<(), LlmError> {
        let value: Value = serde_json::from_str(data).map_err(|error| {
            LlmError::code(
                codes::PROVIDER_PROTOCOL,
                format!("invalid Anthropic SSE JSON: {error}"),
            )
        })?;
        match value.get("type").and_then(Value::as_str) {
            Some("error") => {
                let message = value
                    .get("error")
                    .and_then(|error| error.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("Anthropic stream error");
                return Err(LlmError::code(codes::PROVIDER_PROTOCOL, message));
            }
            Some("message_start") => {
                if let Some(usage) = value
                    .get("message")
                    .and_then(|message| message.get("usage"))
                {
                    self.merge_usage(usage);
                }
            }
            Some("content_block_start") => {
                let index = value.get("index").and_then(Value::as_u64).unwrap_or(0) as u32;
                let block = value.get("content_block").cloned().unwrap_or(Value::Null);
                let block_type = block.get("type").and_then(Value::as_str).unwrap_or("text");
                match block_type {
                    "tool_use" => {
                        let id = block
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let name = block
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        out.push(StreamChunk::BlockStart {
                            index,
                            block_type: crate::llm::block_type::TOOL_CALL.into(),
                        });
                        out.push(StreamChunk::ToolCallDelta {
                            index,
                            id: id.clone(),
                            name: Some(name.clone()),
                            arguments_delta: String::new(),
                        });
                        self.blocks.insert(
                            index,
                            Block::Tool {
                                id,
                                name,
                                arguments: String::new(),
                            },
                        );
                    }
                    "thinking" | "redacted_thinking" => {
                        out.push(StreamChunk::BlockStart {
                            index,
                            block_type: crate::llm::block_type::REASONING.into(),
                        });
                        self.blocks.insert(index, Block::Reasoning(String::new()));
                    }
                    _ => {
                        out.push(StreamChunk::BlockStart {
                            index,
                            block_type: crate::llm::block_type::TEXT.into(),
                        });
                        self.blocks.insert(index, Block::Text(String::new()));
                    }
                }
                if !self.order.contains(&index) {
                    self.order.push(index);
                }
            }
            Some("content_block_delta") => {
                let index = value.get("index").and_then(Value::as_u64).unwrap_or(0) as u32;
                let delta = value.get("delta").cloned().unwrap_or(Value::Null);
                match delta.get("type").and_then(Value::as_str) {
                    Some("text_delta") => {
                        let text = delta
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if let Some(Block::Text(current)) = self.blocks.get_mut(&index) {
                            current.push_str(text);
                        }
                        out.push(StreamChunk::TextDelta {
                            index,
                            text: text.to_string(),
                        });
                    }
                    Some("thinking_delta") => {
                        let text = delta
                            .get("thinking")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if let Some(Block::Reasoning(current)) = self.blocks.get_mut(&index) {
                            current.push_str(text);
                        }
                        out.push(StreamChunk::ReasoningDelta {
                            index,
                            text: text.to_string(),
                        });
                    }
                    Some("input_json_delta") => {
                        let partial = delta
                            .get("partial_json")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if let Some(Block::Tool { id, arguments, .. }) = self.blocks.get_mut(&index)
                        {
                            arguments.push_str(partial);
                            out.push(StreamChunk::ToolCallDelta {
                                index,
                                id: id.clone(),
                                name: None,
                                arguments_delta: partial.to_string(),
                            });
                        }
                    }
                    _ => {}
                }
            }
            Some("content_block_stop") => {
                let index = value.get("index").and_then(Value::as_u64).unwrap_or(0) as u32;
                if let Some(block) = self.blocks.remove(&index) {
                    let block = match block {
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
                    };
                    out.push(StreamChunk::BlockEnd { index, block });
                }
            }
            Some("message_delta") => {
                if let Some(reason) = value
                    .get("delta")
                    .and_then(|delta| delta.get("stop_reason"))
                    .and_then(Value::as_str)
                {
                    self.finish_reason = Some(reason.to_string());
                }
                if let Some(usage) = value.get("usage") {
                    self.merge_usage(usage);
                }
            }
            Some("message_stop") => {
                self.saw_message_stop = true;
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
                let block = match block {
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
                };
                out.push(StreamChunk::BlockEnd { index, block });
            }
        }
        if self.has_usage {
            out.push(StreamChunk::Usage {
                usage: self.usage.clone(),
            });
        }
        let reason = forced.unwrap_or_else(|| {
            if self.finish_reason.is_none() && !self.saw_message_stop {
                FinishReason::Error {
                    failure: premature_eof_failure(),
                }
            } else {
                stop_reason(self.finish_reason.as_deref(), false)
            }
        });
        out.push(StreamChunk::Finish {
            reason,
            replay_state: None,
        });
    }

    fn is_done(&self) -> bool {
        self.saw_message_stop
    }

    fn has_terminal_signal(&self) -> bool {
        self.saw_message_stop || self.finish_reason.is_some()
    }
}

impl AnthropicParser {
    fn merge_usage(&mut self, usage: &Value) {
        if let Some(input) = usage.get("input_tokens").and_then(Value::as_u64) {
            self.usage.input_tokens = input;
        }
        if let Some(output) = usage.get("output_tokens").and_then(Value::as_u64) {
            self.usage.output_tokens = output;
        }
        if let Some(cache_read) = usage.get("cache_read_input_tokens").and_then(Value::as_u64) {
            self.usage.cache_read_tokens = (cache_read != 0).then_some(cache_read);
        }
        if let Some(cache_write) = usage
            .get("cache_creation_input_tokens")
            .and_then(Value::as_u64)
        {
            self.usage.cache_write_tokens = (cache_write != 0).then_some(cache_write);
        }
        self.usage.total_tokens = usage
            .get("total_tokens")
            .and_then(Value::as_u64)
            .or_else(|| {
                Some(
                    self.usage.input_tokens
                        + self.usage.output_tokens
                        + self.usage.cache_read_tokens.unwrap_or(0)
                        + self.usage.cache_write_tokens.unwrap_or(0),
                )
            });
        self.has_usage = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::ToolSchema;

    fn parse(lines: &[&str]) -> Vec<StreamChunk> {
        let mut parser = AnthropicParser::default();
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
    fn body_moves_system_out_and_merges_consecutive_users() {
        let mut options = GenerateOptions::new("anthropic", "claude");
        options.messages = vec![
            Message::system("prompt"),
            Message::user("a"),
            Message::user("b"),
            Message::assistant(vec![ContentBlock::text("x")], "anthropic", "claude"),
            Message::tool_result("c1", vec![ContentBlock::text("r")], false),
        ];
        options.tools = vec![ToolSchema::new("read", "d", json!({}))];
        let body = build_body(
            &options,
            &ModelProfile {
                context_window: Some(1000),
                ..Default::default()
            },
        );
        assert_eq!(body["system"], "prompt");
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["messages"][0]["content"].as_array().unwrap().len(), 2);
        assert_eq!(body["messages"][2]["content"][0]["type"], "tool_result");
        assert_eq!(body["tools"][0]["input_schema"], json!({}));
        assert!(body["max_tokens"].as_u64().unwrap() >= 1024);
    }

    #[test]
    fn tool_result_images_travel_inside_tool_result() {
        let mut options = GenerateOptions::new("anthropic", "claude");
        options.messages = vec![
            Message::assistant(
                vec![ContentBlock::ToolCall {
                    id: "c1".into(),
                    name: "read_image".into(),
                    arguments: r#"{"file_path":"panda.jpg"}"#.into(),
                }],
                "anthropic",
                "claude",
            ),
            Message::tool_result(
                "c1",
                vec![ContentBlock::Image {
                    attachment: crate::llm::AttachmentRef {
                        id: "img".into(),
                        media_type: Some("image/jpeg".into()),
                        path: Some("panda.jpg".into()),
                        data: Some("abc".into()),
                        ..Default::default()
                    },
                    offloaded: None,
                }],
                false,
            ),
        ];
        let body = build_body(&options, &ModelProfile::default());
        let result = &body["messages"][1]["content"][0];
        assert_eq!(result["type"], "tool_result");
        let content = result["content"].as_array().expect("tool_result content");
        assert!(content.iter().any(|block| {
            block["type"] == "text" && block["text"].as_str().unwrap_or("").contains("panda.jpg")
        }));
        assert!(content.iter().any(|block| {
            block["type"] == "image"
                && block["source"]["type"] == "base64"
                && block["source"]["data"] == "abc"
        }));
    }

    #[test]
    fn clean_eof_before_message_stop_is_a_transport_error() {
        let chunks = parse(&[
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking"}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"plan"}}"#,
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
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text"}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hi"}}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#,
            r#"{"type":"message_stop"}"#,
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
    fn text_thinking_and_tool_events_assemble() {
        let chunks = parse(&[
            r#"{"type":"message_start","message":{"usage":{"input_tokens":10,"cache_read_input_tokens":4}}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking"}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"plan"}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            r#"{"type":"content_block_start","index":1,"content_block":{"type":"text"}}"#,
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"hi"}}"#,
            r#"{"type":"content_block_stop","index":1}"#,
            r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"t1","name":"read"}}"#,
            r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"file_path\":\"a\"}"}}"#,
            r#"{"type":"content_block_stop","index":2}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":3}}"#,
            r#"{"type":"message_stop"}"#,
        ]);
        assert!(chunks.iter().any(|chunk| matches!(
            chunk,
            StreamChunk::BlockEnd {
                block: ContentBlock::ToolCall { name, arguments, .. },
                ..
            } if name == "read" && arguments == r#"{"file_path":"a"}"#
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
                StreamChunk::Usage { usage } => Some(usage.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(usage.input_tokens, 10);
        assert_eq!(usage.cache_read_tokens, Some(4));
        assert_eq!(usage.output_tokens, 3);
    }
}
