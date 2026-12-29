//! `google-generative-ai` and `google-vertex` adapters.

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

/// Which Gemini endpoint a route uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoogleKind {
    /// `generativelanguage.googleapis.com`.
    GenerativeAi,
    /// `{location}-aiplatform.googleapis.com`.
    Vertex,
}

/// Adapter for Gemini's streaming generate-content protocol.
pub struct GoogleAdapter {
    kind: GoogleKind,
}

impl GoogleAdapter {
    /// Build the adapter for one endpoint family.
    pub fn new(kind: GoogleKind) -> Self {
        Self { kind }
    }
}

#[async_trait]
impl LlmAdapter for GoogleAdapter {
    fn api(&self) -> &'static str {
        match self.kind {
            GoogleKind::GenerativeAi => "google-generative-ai",
            GoogleKind::Vertex => "google-vertex",
        }
    }

    async fn stream(
        &self,
        route: &ProviderRoute,
        profile: &ModelProfile,
        options: GenerateOptions,
    ) -> Result<LlmStream, LlmError> {
        let url = resolve_url(&self.kind, &route.base_url, &options.model)?;
        let body = build_body(&options, profile);
        let mut headers = vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("accept".to_string(), "text/event-stream".to_string()),
        ];
        if !route.api_key.is_empty() {
            let key = crate::llm::sanitize_api_key(&route.api_key);
            headers.push(("x-goog-api-key".to_string(), key.clone()));
            if self.kind == GoogleKind::Vertex {
                headers.push(("authorization".to_string(), format!("Bearer {key}")));
            }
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
            SseStream::new(response, GoogleParser::default(), options.cancel)
                .with_idle_timeout(idle_timeout),
        ))
    }
}

fn resolve_url(kind: &GoogleKind, base_url: &str, model: &str) -> Result<String, LlmError> {
    let location = std::env::var("GOOGLE_CLOUD_LOCATION")
        .or_else(|_| std::env::var("GOOGLE_CLOUD_REGION"))
        .unwrap_or_else(|_| "us-central1".to_string());
    let project = std::env::var("GOOGLE_CLOUD_PROJECT")
        .or_else(|_| std::env::var("GCLOUD_PROJECT"))
        .unwrap_or_default();
    let raw = base_url.replace("{location}", &location);
    let base = raw.trim_end_matches('/');
    match kind {
        GoogleKind::GenerativeAi => Ok(format!(
            "{base}/models/{model}:streamGenerateContent?alt=sse"
        )),
        GoogleKind::Vertex => {
            if project.is_empty() {
                return Err(LlmError::code(
                    codes::INVALID_REQUEST,
                    "google-vertex requires GOOGLE_CLOUD_PROJECT (or GCLOUD_PROJECT)",
                ));
            }
            if base.contains("/publishers/google/models") {
                Ok(format!("{base}:streamGenerateContent?alt=sse"))
            } else if base.ends_with("/v1") {
                Ok(format!(
                    "{base}/projects/{project}/locations/{location}/publishers/google/models/{model}:streamGenerateContent?alt=sse"
                ))
            } else {
                Ok(format!(
                    "{base}/v1/projects/{project}/locations/{location}/publishers/google/models/{model}:streamGenerateContent?alt=sse"
                ))
            }
        }
    }
}

fn build_body(options: &GenerateOptions, _profile: &ModelProfile) -> Value {
    let mut system_parts = Vec::new();
    let mut contents: Vec<Value> = Vec::new();
    let mut tool_names: BTreeMap<String, String> = BTreeMap::new();

    for message in &options.messages {
        match message {
            Message::System { content, .. } | Message::Developer { content, .. } => {
                let text = crate::llm::extract_text_content(content, "\n");
                if !text.is_empty() {
                    system_parts.push(json!({ "text": text }));
                }
            }
            Message::User { content, .. } => {
                push_content(&mut contents, "user", project_user_parts(content));
            }
            Message::Assistant { content, .. } => {
                let mut parts = Vec::new();
                for block in content {
                    match block {
                        ContentBlock::Text { text } => parts.push(json!({ "text": text })),
                        ContentBlock::ToolCall {
                            id,
                            name,
                            arguments,
                        } => {
                            tool_names.insert(id.clone(), name.clone());
                            let args: Value =
                                serde_json::from_str(arguments).unwrap_or_else(|_| json!({}));
                            parts.push(json!({
                                "functionCall": { "name": name, "args": args }
                            }));
                        }
                        _ => {}
                    }
                }
                push_content(&mut contents, "model", parts);
            }
            Message::Tool {
                content,
                tool_call_id,
                ..
            } => {
                let name = tool_names
                    .get(tool_call_id)
                    .cloned()
                    .unwrap_or_else(|| tool_call_id.clone());
                let text = crate::llm::tool_result_text(content);
                let mut parts = vec![json!({
                    "functionResponse": {
                        "name": name,
                        "response": { "result": text }
                    }
                })];
                for image in crate::llm::inline_images(content) {
                    parts.push(json!({
                        "inlineData": {
                            "mimeType": image.media_type,
                            "data": image.data,
                        }
                    }));
                }
                push_content(&mut contents, "user", parts);
            }
        }
    }
    if let Some(system) = &options.system {
        if !system.is_empty() {
            system_parts.insert(0, json!({ "text": system }));
        }
    }

    let mut body = Map::new();
    body.insert("contents".into(), Value::Array(contents));
    if !system_parts.is_empty() {
        body.insert("systemInstruction".into(), json!({ "parts": system_parts }));
    }
    if !options.tools.is_empty() {
        body.insert(
            "tools".into(),
            json!([{
                "functionDeclarations": options.tools.iter().map(|tool| json!({
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters,
                })).collect::<Vec<_>>()
            }]),
        );
    }
    let mut generation = Map::new();
    if let Some(temperature) = options.temperature {
        generation.insert("temperature".into(), json!(temperature));
    }
    if let Some(max_tokens) = options.max_tokens {
        generation.insert("maxOutputTokens".into(), json!(max_tokens));
    }
    if let Some(effort) = options.reasoning_effort.as_deref() {
        if !matches!(effort, "" | "off" | "none") {
            generation.insert(
                "thinkingConfig".into(),
                json!({ "thinkingBudget": effort_budget(effort) }),
            );
        }
    }
    if !options.stop.is_empty() {
        generation.insert("stopSequences".into(), json!(options.stop));
    }
    body.insert("generationConfig".into(), Value::Object(generation));
    Value::Object(body)
}

fn effort_budget(effort: &str) -> u64 {
    match effort {
        "minimal" => 1024,
        "low" => 2048,
        "medium" => 8192,
        "high" => 16384,
        "xhigh" | "x-high" | "max" => 24576,
        _ => 8192,
    }
}

fn push_content(contents: &mut Vec<Value>, role: &str, parts: Vec<Value>) {
    if parts.is_empty() {
        return;
    }
    if let Some(last) = contents.last_mut() {
        if last["role"] == role {
            if let Some(existing) = last["parts"].as_array_mut() {
                existing.extend(parts);
            }
            return;
        }
    }
    contents.push(json!({ "role": role, "parts": parts }));
}

fn project_user_parts(content: &[ContentBlock]) -> Vec<Value> {
    content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } => Some(json!({ "text": text })),
            ContentBlock::Image { attachment, .. } => match &attachment.data {
                Some(data) => Some(json!({
                    "inlineData": {
                        "mimeType": attachment.media_type.clone().unwrap_or_else(|| "image/png".into()),
                        "data": data,
                    }
                })),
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
struct GoogleParser {
    text_index: Option<u32>,
    reasoning_index: Option<u32>,
    text: String,
    reasoning: String,
    next_index: u32,
    tool_calls: u32,
    usage: TokenUsage,
    has_usage: bool,
    finish_reason: Option<String>,
    saw_finish: bool,
    finished: bool,
}

impl GoogleParser {
    fn alloc_index(&mut self) -> u32 {
        let index = self.next_index;
        self.next_index += 1;
        index
    }
}

impl SseParser for GoogleParser {
    fn line(&mut self, data: &str, out: &mut Vec<StreamChunk>) -> Result<(), LlmError> {
        let value: Value = serde_json::from_str(data).map_err(|error| {
            LlmError::code(
                codes::PROVIDER_PROTOCOL,
                format!("invalid Gemini SSE JSON: {error}"),
            )
        })?;
        if let Some(error) = value.get("error") {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Gemini stream error");
            return Err(LlmError::code(codes::PROVIDER_PROTOCOL, message));
        }
        if let Some(usage) = value.get("usageMetadata") {
            let prompt = usage
                .get("promptTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let cached = usage
                .get("cachedContentTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let output = usage
                .get("candidatesTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let thoughts = usage.get("thoughtsTokenCount").and_then(Value::as_u64);
            self.usage = TokenUsage {
                input_tokens: prompt.saturating_sub(cached),
                output_tokens: output,
                total_tokens: usage
                    .get("totalTokenCount")
                    .and_then(Value::as_u64)
                    .or(Some(prompt + output + thoughts.unwrap_or(0))),
                cache_read_tokens: (cached != 0).then_some(cached),
                cache_write_tokens: None,
                reasoning_tokens: thoughts,
            };
            self.has_usage = true;
        }
        let Some(candidate) = value
            .get("candidates")
            .and_then(Value::as_array)
            .and_then(|candidates| candidates.first())
        else {
            return Ok(());
        };
        if let Some(reason) = candidate.get("finishReason").and_then(Value::as_str) {
            self.finish_reason = Some(reason.to_string());
            self.saw_finish = true;
        }
        let Some(parts) = candidate
            .get("content")
            .and_then(|content| content.get("parts"))
            .and_then(Value::as_array)
        else {
            return Ok(());
        };
        for part in parts {
            if let Some(function_call) = part.get("functionCall") {
                let name = function_call
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let args = function_call
                    .get("args")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let arguments = serde_json::to_string(&args).unwrap_or_else(|_| "{}".into());
                self.tool_calls += 1;
                let id = format!("call_{}", self.tool_calls);
                let index = self.alloc_index();
                out.push(StreamChunk::BlockStart {
                    index,
                    block_type: crate::llm::block_type::TOOL_CALL.into(),
                });
                out.push(StreamChunk::ToolCallDelta {
                    index,
                    id: id.clone(),
                    name: Some(name.clone()),
                    arguments_delta: arguments.clone(),
                });
                out.push(StreamChunk::BlockEnd {
                    index,
                    block: ContentBlock::ToolCall {
                        id,
                        name,
                        arguments,
                    },
                });
                continue;
            }
            let Some(text) = part.get("text").and_then(Value::as_str) else {
                continue;
            };
            if part.get("thought").and_then(Value::as_bool) == Some(true) {
                let index = match self.reasoning_index {
                    Some(index) => index,
                    None => {
                        let index = self.alloc_index();
                        self.reasoning_index = Some(index);
                        out.push(StreamChunk::BlockStart {
                            index,
                            block_type: crate::llm::block_type::REASONING.into(),
                        });
                        index
                    }
                };
                self.reasoning.push_str(text);
                out.push(StreamChunk::ReasoningDelta {
                    index,
                    text: text.to_string(),
                });
            } else {
                let index = match self.text_index {
                    Some(index) => index,
                    None => {
                        let index = self.alloc_index();
                        self.text_index = Some(index);
                        out.push(StreamChunk::BlockStart {
                            index,
                            block_type: crate::llm::block_type::TEXT.into(),
                        });
                        index
                    }
                };
                self.text.push_str(text);
                out.push(StreamChunk::TextDelta {
                    index,
                    text: text.to_string(),
                });
            }
        }
        Ok(())
    }

    fn finish(&mut self, out: &mut Vec<StreamChunk>, forced: Option<FinishReason>) {
        if self.finished {
            return;
        }
        self.finished = true;
        if let Some(index) = self.reasoning_index.take() {
            out.push(StreamChunk::BlockEnd {
                index,
                block: ContentBlock::Reasoning {
                    text: std::mem::take(&mut self.reasoning),
                },
            });
        }
        if let Some(index) = self.text_index.take() {
            out.push(StreamChunk::BlockEnd {
                index,
                block: ContentBlock::Text {
                    text: std::mem::take(&mut self.text),
                },
            });
        }
        if self.has_usage {
            out.push(StreamChunk::Usage {
                usage: self.usage.clone(),
            });
        }
        let reason = forced.unwrap_or_else(|| {
            if !self.saw_finish {
                FinishReason::Error {
                    failure: premature_eof_failure(),
                }
            } else if self.tool_calls > 0 {
                FinishReason::ToolCalls
            } else {
                match self.finish_reason.as_deref() {
                    Some("MAX_TOKENS") => FinishReason::MaxTokens,
                    Some("SAFETY") | Some("RECITATION") | Some("BLOCKLIST") => FinishReason::Stop,
                    _ => FinishReason::Stop,
                }
            }
        });
        out.push(StreamChunk::Finish {
            reason,
            replay_state: None,
        });
    }

    fn is_done(&self) -> bool {
        self.saw_finish
    }

    fn has_terminal_signal(&self) -> bool {
        self.saw_finish
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(lines: &[&str]) -> Vec<StreamChunk> {
        let mut parser = GoogleParser::default();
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
    fn body_uses_model_role_and_function_parts() {
        let mut options = GenerateOptions::new("google", "gemini");
        options.messages = vec![
            Message::system("prompt"),
            Message::user("hi"),
            Message::assistant(
                vec![ContentBlock::ToolCall {
                    id: "c1".into(),
                    name: "read".into(),
                    arguments: r#"{"file_path":"a"}"#.into(),
                }],
                "google",
                "gemini",
            ),
            Message::tool_result("c1", vec![ContentBlock::text("ok")], false),
        ];
        let body = build_body(&options, &ModelProfile::default());
        assert_eq!(body["systemInstruction"]["parts"][0]["text"], "prompt");
        assert_eq!(body["contents"][0]["role"], "user");
        assert_eq!(body["contents"][1]["role"], "model");
        assert_eq!(
            body["contents"][1]["parts"][0]["functionCall"]["name"],
            "read"
        );
        assert_eq!(
            body["contents"][2]["parts"][0]["functionResponse"]["name"],
            "read"
        );
    }

    #[test]
    fn tool_result_images_are_inlined_next_to_the_function_response() {
        let mut options = GenerateOptions::new("google", "gemini");
        options.messages = vec![
            Message::assistant(
                vec![ContentBlock::ToolCall {
                    id: "c1".into(),
                    name: "read_image".into(),
                    arguments: r#"{"file_path":"panda.jpg"}"#.into(),
                }],
                "google",
                "gemini",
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
        let parts = body["contents"][1]["parts"].as_array().expect("parts");
        assert_eq!(parts[0]["functionResponse"]["name"], "read_image");
        assert_eq!(parts[1]["inlineData"]["mimeType"], "image/jpeg");
        assert_eq!(parts[1]["inlineData"]["data"], "abc");
    }

    #[test]
    fn clean_eof_without_finish_reason_is_a_transport_error() {
        let chunks =
            parse(&[r#"{"candidates":[{"content":{"parts":[{"text":"plan","thought":true}]}}]}"#]);
        assert!(matches!(
            chunks.last(),
            Some(StreamChunk::Finish {
                reason: FinishReason::Error { failure },
                ..
            }) if failure.code == codes::TRANSPORT
                && failure.message.contains("closed before end marker")
        ));
        let chunks = parse(&[
            r#"{"candidates":[{"content":{"parts":[{"text":"hi"}]},"finishReason":"STOP"}]}"#,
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
    fn text_thoughts_function_calls_and_usage_assemble() {
        let chunks = parse(&[
            r#"{"candidates":[{"content":{"parts":[{"text":"Hel"}]}}]}"#,
            r#"{"candidates":[{"content":{"parts":[{"text":"lo"},{"text":"plan","thought":true}]}}]}"#,
            r#"{"candidates":[{"content":{"parts":[{"functionCall":{"name":"read","args":{"file_path":"a"}}}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":10,"candidatesTokenCount":2,"cachedContentTokenCount":4,"totalTokenCount":12}}"#,
        ]);
        assert!(chunks
            .iter()
            .any(|chunk| matches!(chunk, StreamChunk::TextDelta { text, .. } if text == "Hel")));
        assert!(chunks.iter().any(|chunk| matches!(
            chunk,
            StreamChunk::ReasoningDelta { text, .. } if text == "plan"
        )));
        assert!(chunks.iter().any(|chunk| matches!(
            chunk,
            StreamChunk::BlockEnd {
                block: ContentBlock::ToolCall { name, arguments, .. },
                ..
            } if name == "read" && arguments.contains("file_path")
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
        assert_eq!(usage.input_tokens, 6);
        assert_eq!(usage.cache_read_tokens, Some(4));
    }
}
