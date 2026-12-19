//! `openai-responses` family: OpenAI Responses, Azure Responses and Codex.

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

/// Which Responses-compatible endpoint a route uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResponsesKind {
    /// `https://api.openai.com/v1/responses`
    OpenAi,
    /// `{base}/responses?api-version=v1`, `api-key` header.
    Azure,
    /// `{base}/codex/responses`.
    Codex,
}

/// Adapter for the three Responses protocols.
pub struct ResponsesAdapter {
    kind: ResponsesKind,
}

impl ResponsesAdapter {
    /// Build the adapter for one endpoint family.
    pub fn new(kind: ResponsesKind) -> Self {
        Self { kind }
    }
}

#[async_trait]
impl LlmAdapter for ResponsesAdapter {
    fn api(&self) -> &'static str {
        match self.kind {
            ResponsesKind::OpenAi => "openai-responses",
            ResponsesKind::Azure => "azure-openai-responses",
            ResponsesKind::Codex => "openai-codex-responses",
        }
    }

    async fn stream(
        &self,
        route: &ProviderRoute,
        profile: &ModelProfile,
        options: GenerateOptions,
    ) -> Result<LlmStream, LlmError> {
        let url = resolve_url(&self.kind, &route.base_url);
        let body = build_body(&options, profile, self.kind);
        let mut headers = vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("accept".to_string(), "text/event-stream".to_string()),
        ];
        if self.kind == ResponsesKind::Azure {
            if !route.api_key.is_empty() {
                headers.push((
                    "api-key".to_string(),
                    crate::llm::sanitize_api_key(&route.api_key),
                ));
            }
        } else if !route.api_key.is_empty() {
            headers.push((
                "authorization".to_string(),
                format!("Bearer {}", crate::llm::sanitize_api_key(&route.api_key)),
            ));
        }
        if self.kind == ResponsesKind::Codex {
            headers.push((
                "OpenAI-Beta".to_string(),
                "responses=experimental".to_string(),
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
            SseStream::new(response, ResponsesParser::default(), options.cancel)
                .with_idle_timeout(idle_timeout),
        ))
    }
}

fn resolve_url(kind: &ResponsesKind, base_url: &str) -> String {
    let base = base_url.trim_end_matches('/');
    match kind {
        ResponsesKind::OpenAi => format!("{base}/responses"),
        ResponsesKind::Azure => {
            let base = if base.contains("/openai/v1") {
                base.to_string()
            } else if let Ok(mut url) = reqwest::Url::parse(base) {
                let azure_host = url.host_str().is_some_and(|host| {
                    host.ends_with(".openai.azure.com")
                        || host.ends_with(".cognitiveservices.azure.com")
                        || host.ends_with(".ai.azure.com")
                });
                if azure_host {
                    url.set_path("/openai/v1");
                }
                url.to_string().trim_end_matches('/').to_string()
            } else {
                base.to_string()
            };
            format!("{base}/responses?api-version=v1")
        }
        ResponsesKind::Codex => {
            if base.ends_with("/codex/responses") {
                base.to_string()
            } else if base.ends_with("/codex") {
                format!("{base}/responses")
            } else {
                format!("{base}/codex/responses")
            }
        }
    }
}

fn build_body(options: &GenerateOptions, profile: &ModelProfile, kind: ResponsesKind) -> Value {
    let mut instructions = Vec::new();
    let mut input: Vec<Value> = Vec::new();
    let mut pending_images: Vec<Value> = Vec::new();
    for message in &options.messages {
        if !matches!(message, Message::Tool { .. }) {
            flush_tool_images(&mut input, &mut pending_images);
        }
        match message {
            Message::System { content, .. } | Message::Developer { content, .. } => {
                let text = crate::llm::extract_text_content(content, "\n");
                if !text.is_empty() {
                    instructions.push(text);
                }
            }
            Message::User { content, .. } => {
                input.push(json!({
                    "role": "user",
                    "content": project_user_content(content),
                }));
            }
            Message::Assistant { content, .. } => {
                let text = crate::llm::extract_text_content(content, "");
                if !text.is_empty() {
                    input.push(json!({
                        "role": "assistant",
                        "content": [{ "type": "output_text", "text": text }],
                    }));
                }
                for block in content {
                    if let ContentBlock::ToolCall {
                        id,
                        name,
                        arguments,
                    } = block
                    {
                        input.push(json!({
                            "type": "function_call",
                            "call_id": id,
                            "name": name,
                            "arguments": arguments,
                        }));
                    }
                }
            }
            Message::Tool {
                content,
                tool_call_id,
                ..
            } => {
                input.push(json!({
                    "type": "function_call_output",
                    "call_id": tool_call_id,
                    "output": crate::llm::tool_result_text(content),
                }));
                pending_images.extend(project_user_content(content).into_iter().filter(|part| {
                    part.get("type").and_then(Value::as_str) == Some("input_image")
                }));
            }
        }
    }
    flush_tool_images(&mut input, &mut pending_images);

    let mut body = Map::new();
    body.insert("model".into(), json!(options.model));
    body.insert("stream".into(), json!(true));
    if let Some(system) = &options.system {
        if !system.is_empty() {
            instructions.insert(0, system.clone());
        }
    }
    if !instructions.is_empty() {
        body.insert("instructions".into(), json!(instructions.join("\n\n")));
    }
    body.insert("input".into(), Value::Array(input));
    if !options.tools.is_empty() {
        body.insert(
            "tools".into(),
            Value::Array(
                options
                    .tools
                    .iter()
                    .map(|tool| {
                        json!({
                            "type": "function",
                            "name": tool.name,
                            "description": tool.description,
                            "parameters": tool.parameters,
                            "strict": false,
                        })
                    })
                    .collect(),
            ),
        );
    }
    if let Some(max_tokens) = options.max_tokens.or(profile.max_tokens) {
        body.insert("max_output_tokens".into(), json!(max_tokens));
    }
    if let Some(temperature) = options.temperature {
        body.insert("temperature".into(), json!(temperature));
    }
    if profile.supports_reasoning {
        if let Some(effort) = options.reasoning_effort.as_deref() {
            if !matches!(effort, "" | "off") {
                body.insert(
                    "reasoning".into(),
                    json!({ "effort": map_effort(effort), "summary": "auto" }),
                );
            }
        }
    }
    if kind == ResponsesKind::Codex {
        body.insert("store".into(), json!(false));
    }
    Value::Object(body)
}

fn map_effort(effort: &str) -> &str {
    match effort {
        "minimal" => "minimal",
        "low" => "low",
        "medium" => "medium",
        "high" | "xhigh" | "x-high" | "max" => "high",
        "none" => "none",
        _ => "medium",
    }
}

fn project_user_content(content: &[ContentBlock]) -> Vec<Value> {
    content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } => Some(json!({ "type": "input_text", "text": text })),
            ContentBlock::Image { attachment, .. } => match &attachment.data {
                Some(data) => {
                    let media_type = attachment
                        .media_type
                        .clone()
                        .unwrap_or_else(|| "image/png".into());
                    Some(json!({
                        "type": "input_image",
                        "image_url": format!("data:{media_type};base64,{data}")
                    }))
                }
                None => Some(json!({
                    "type": "input_text",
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

fn flush_tool_images(input: &mut Vec<Value>, images: &mut Vec<Value>) {
    if images.is_empty() {
        return;
    }
    input.push(json!({
        "role": "user",
        "content": std::mem::take(images),
    }));
}

#[derive(Default)]
struct ResponsesParser {
    blocks: BTreeMap<u32, Block>,
    order: Vec<u32>,
    item_ids: BTreeMap<String, u32>,
    usage: TokenUsage,
    has_usage: bool,
    finish_reason: Option<FinishReason>,
    incomplete_reason: Option<String>,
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

impl SseParser for ResponsesParser {
    fn line(&mut self, data: &str, out: &mut Vec<StreamChunk>) -> Result<(), LlmError> {
        let value: Value = serde_json::from_str(data).map_err(|error| {
            LlmError::code(
                codes::PROVIDER_PROTOCOL,
                format!("invalid Responses SSE JSON: {error}"),
            )
        })?;
        let event_type = value.get("type").and_then(Value::as_str).unwrap_or("");
        match event_type {
            "error" | "response.failed" => {
                let message = value
                    .get("error")
                    .and_then(|error| error.get("message"))
                    .or_else(|| {
                        value
                            .get("response")
                            .and_then(|r| r.get("error"))
                            .and_then(|e| e.get("message"))
                    })
                    .and_then(Value::as_str)
                    .unwrap_or("Responses stream error");
                self.finish_reason = Some(FinishReason::Error {
                    failure: crate::llm::LlmFailure::new(codes::PROVIDER_PROTOCOL, message),
                });
                self.saw_terminal = true;
            }
            "response.output_item.added" => {
                let index = value
                    .get("output_index")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as u32;
                let item = value.get("item").cloned().unwrap_or(Value::Null);
                let item_type = item.get("type").and_then(Value::as_str).unwrap_or("");
                if let Some(id) = item.get("id").and_then(Value::as_str) {
                    self.item_ids.insert(id.to_string(), index);
                }
                match item_type {
                    "function_call" => {
                        let id = item
                            .get("call_id")
                            .or_else(|| item.get("id"))
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let name = item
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
                    "reasoning" => {
                        self.add_block(index, Block::Reasoning(String::new()), out);
                    }
                    "message" => {
                        self.add_block(index, Block::Text(String::new()), out);
                    }
                    _ => {}
                }
            }
            "response.output_text.delta" | "response.refusal.delta" => {
                let index = self.block_index(&value);
                let delta = value
                    .get("delta")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if let Some(Block::Text(current)) = self.blocks.get_mut(&index) {
                    current.push_str(delta);
                }
                out.push(StreamChunk::TextDelta {
                    index,
                    text: delta.to_string(),
                });
            }
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                let index = self.block_index(&value);
                let delta = value
                    .get("delta")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                match self.blocks.get_mut(&index) {
                    Some(Block::Reasoning(current)) => current.push_str(delta),
                    Some(entry) => {
                        *entry = Block::Reasoning(delta.to_string());
                    }
                    None => {
                        self.add_block(index, Block::Reasoning(String::new()), out);
                    }
                }
                if !self.order.contains(&index) {
                    self.order.push(index);
                }
                out.push(StreamChunk::ReasoningDelta {
                    index,
                    text: delta.to_string(),
                });
            }
            "response.function_call_arguments.delta" => {
                let index = self.block_index(&value);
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
            "response.output_item.done" => {
                let item = value.get("item").cloned().unwrap_or(Value::Null);
                if item.get("type").and_then(Value::as_str) == Some("reasoning") {
                    let index = self.block_index(&value);
                    if !self.blocks.contains_key(&index) {
                        self.add_block(index, Block::Reasoning(String::new()), out);
                    }
                }
            }
            "response.completed" | "response.incomplete" => {
                if let Some(response) = value.get("response") {
                    self.read_usage(response);
                    if let Some(reason) = response
                        .get("incomplete_details")
                        .and_then(|details| details.get("reason"))
                        .and_then(Value::as_str)
                    {
                        self.incomplete_reason = Some(reason.to_string());
                    }
                }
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
        let has_tools = self
            .blocks
            .values()
            .any(|block| matches!(block, Block::Tool { .. }));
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
            if self.finish_reason.is_none() && !self.saw_terminal {
                FinishReason::Error {
                    failure: premature_eof_failure(),
                }
            } else if has_tools {
                FinishReason::ToolCalls
            } else if self.incomplete_reason.as_deref() == Some("max_output_tokens") {
                FinishReason::MaxTokens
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

impl ResponsesParser {
    fn block_index(&self, value: &Value) -> u32 {
        if let Some(id) = value.get("item_id").and_then(Value::as_str) {
            if let Some(index) = self.item_ids.get(id) {
                return *index;
            }
        }
        value
            .get("output_index")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32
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

    fn read_usage(&mut self, response: &Value) {
        let Some(usage) = response.get("usage") else {
            return;
        };
        let input = usage
            .get("input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let details = usage.get("input_tokens_details");
        let cached = details
            .and_then(|details| details.get("cached_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let cache_write = details
            .and_then(|details| details.get("cache_write_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let output = usage
            .get("output_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let reasoning = usage
            .get("output_tokens_details")
            .and_then(|details| details.get("reasoning_tokens"))
            .and_then(Value::as_u64);
        self.usage = TokenUsage {
            input_tokens: input.saturating_sub(cached).saturating_sub(cache_write),
            output_tokens: output,
            total_tokens: usage.get("total_tokens").and_then(Value::as_u64),
            cache_read_tokens: (cached != 0).then_some(cached),
            cache_write_tokens: (cache_write != 0).then_some(cache_write),
            reasoning_tokens: reasoning,
        };
        self.has_usage = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(lines: &[&str]) -> Vec<StreamChunk> {
        let mut parser = ResponsesParser::default();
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
    fn urls_match_each_endpoint_family() {
        assert_eq!(
            resolve_url(&ResponsesKind::OpenAi, "https://api.openai.com/v1"),
            "https://api.openai.com/v1/responses"
        );
        assert_eq!(
            resolve_url(&ResponsesKind::Azure, "https://r.openai.azure.com"),
            "https://r.openai.azure.com/openai/v1/responses?api-version=v1"
        );
        assert_eq!(
            resolve_url(&ResponsesKind::Codex, "https://chatgpt.com/backend-api"),
            "https://chatgpt.com/backend-api/codex/responses"
        );
    }

    #[test]
    fn clean_eof_before_response_completed_is_a_transport_error() {
        let chunks = parse(&[
            r#"{"type":"response.output_item.added","output_index":0,"item":{"id":"i1","type":"reasoning"}}"#,
            r#"{"type":"response.reasoning_summary_text.delta","item_id":"i1","output_index":0,"delta":"plan"}"#,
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
            r#"{"type":"response.output_text.delta","output_index":0,"item_id":"i1","delta":"hi"}"#,
            r#"{"type":"response.completed","response":{}}"#,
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
    fn text_function_calls_and_usage_assemble() {
        let chunks = parse(&[
            r#"{"type":"response.output_item.added","output_index":0,"item":{"id":"i1","type":"message"}}"#,
            r#"{"type":"response.output_text.delta","item_id":"i1","output_index":0,"delta":"Hel"}"#,
            r#"{"type":"response.output_text.delta","item_id":"i1","output_index":0,"delta":"lo"}"#,
            r#"{"type":"response.output_item.done","output_index":0,"item":{"id":"i1","type":"message"}}"#,
            r#"{"type":"response.output_item.added","output_index":1,"item":{"id":"fc1","type":"function_call","call_id":"c1","name":"read"}}"#,
            r#"{"type":"response.function_call_arguments.delta","item_id":"fc1","output_index":1,"delta":"{\"file_path\":\"a\"}"}"#,
            r#"{"type":"response.completed","response":{"usage":{"input_tokens":10,"output_tokens":3,"total_tokens":13,"input_tokens_details":{"cached_tokens":4}}}}"#,
        ]);
        assert!(chunks.iter().any(|chunk| matches!(
            chunk,
            StreamChunk::BlockEnd {
                block: ContentBlock::Text { text },
                ..
            } if text == "Hello"
        )));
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
                StreamChunk::Usage { usage } => Some(usage.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(usage.input_tokens, 6);
        assert_eq!(usage.cache_read_tokens, Some(4));
        assert_eq!(usage.total_tokens, Some(13));
    }

    #[test]
    fn reasoning_summary_streams_as_reasoning() {
        let chunks = parse(&[
            r#"{"type":"response.output_item.added","output_index":0,"item":{"id":"r1","type":"reasoning"}}"#,
            r#"{"type":"response.reasoning_summary_text.delta","item_id":"r1","output_index":0,"delta":"think"}"#,
            r#"{"type":"response.completed","response":{}}"#,
        ]);
        assert!(chunks.iter().any(|chunk| matches!(
            chunk,
            StreamChunk::ReasoningDelta { text, .. } if text == "think"
        )));
    }
}
