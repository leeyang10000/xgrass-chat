//! Convert the JSONL session surface into the settled transcript the UI
//! renders. Live increments still travel as `ChatEvent`.

use serde::Serialize;
use serde_json::{json, Value};

use crate::schedule::ScheduleRecord;
use xgrass_harness::llm::{ContentBlock, Message};
use xgrass_harness::session::Session;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolItem {
    id: String,
    name: String,
    args: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(default)]
    is_error: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<Value>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AttachmentRef {
    name: String,
    path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UsageView {
    input_tokens: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    cache_read_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cache_write_tokens: Option<u64>,
    total_tokens: u64,
    output_tokens: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    first_token_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    decode_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "role", rename_all = "snake_case")]
enum TranscriptItem {
    User {
        text: String,
        timestamp: i64,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<AttachmentRef>,
        #[serde(skip_serializing_if = "Option::is_none")]
        reminder: Option<Value>,
    },
    Assistant {
        text: String,
        thinking: String,
        timestamp: i64,
        #[serde(default)]
        tools: Vec<ToolItem>,
        stop_reason: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        usage: Option<UsageView>,
    },
}

pub fn build(session: &Session, schedules: &[ScheduleRecord]) -> Value {
    let mut items: Vec<TranscriptItem> = Vec::new();
    let mut last_assistant: Option<usize> = None;
    let mut timings: std::collections::BTreeMap<(u64, u64), Value> =
        std::collections::BTreeMap::new();
    for event in session.events() {
        if event.kind == "xgrass/timing" {
            if let (Some(turn), Some(step)) = (
                event.data.get("turn").and_then(Value::as_u64),
                event.data.get("step").and_then(Value::as_u64),
            ) {
                timings.insert((turn, step), event.data.clone());
            }
        }
    }

    for seq in session.surface() {
        let Some(event) = session.events().get(*seq as usize) else {
            continue;
        };
        match event.kind.as_str() {
            "user/message" => {
                let Ok(message) = serde_json::from_value::<Message>(event.data.clone()) else {
                    continue;
                };
                let Message::User { content, source, .. } = &message else {
                    continue;
                };
                let (text, attachments) = split_attachments(content);
                let reminder = parse_reminder(&text);
                items.push(TranscriptItem::User {
                    text,
                    timestamp: event.time,
                    attachments,
                    reminder,
                });
                let _ = source;
            }
            "assistant/message" => {
                let Some(value) = event.data.get("message") else {
                    continue;
                };
                let Ok(message) = serde_json::from_value::<Message>(value.clone()) else {
                    continue;
                };
                let Message::Assistant { content, source, .. } = &message else {
                    continue;
                };
                let mut text = String::new();
                let mut thinking = String::new();
                let mut tools = Vec::new();
                for block in content {
                    match block {
                        ContentBlock::Text { text: value } => text.push_str(value),
                        ContentBlock::Reasoning { text: value } => thinking.push_str(value),
                        ContentBlock::ToolCall {
                            id,
                            name,
                            arguments,
                        } => tools.push(ToolItem {
                            id: id.clone(),
                            name: name.clone(),
                            args: serde_json::from_str(arguments).unwrap_or_else(|_| json!({})),
                            content: None,
                            is_error: false,
                            details: None,
                        }),
                        _ => {}
                    }
                }
                let usage = event
                    .data
                    .get("usage")
                    .and_then(|usage| {
                        serde_json::from_value::<xgrass_harness::llm::TokenUsage>(usage.clone()).ok()
                    })
                    .map(|usage| {
                        let total = usage.total_tokens.unwrap_or_else(|| {
                            usage.billed_input() + usage.output_tokens
                        });
                        UsageView {
                            input_tokens: usage.input_tokens,
                            cache_read_tokens: usage.cache_read_tokens.filter(|value| *value > 0),
                            cache_write_tokens: usage
                                .cache_write_tokens
                                .filter(|value| *value > 0),
                            total_tokens: total,
                            output_tokens: usage.output_tokens,
                            provider: source.provider.clone(),
                            model: source.model.clone(),
                            first_token_ms: None,
                            decode_ms: None,
                            duration_ms: None,
                        }
                    });
                let turn = event.data.get("turn").and_then(Value::as_u64).unwrap_or(0);
                let step = event.data.get("step").and_then(Value::as_u64).unwrap_or(0);
                let mut usage = usage;
                if let Some(timing) = timings.get(&(turn, step)) {
                    if let Some(usage) = usage.as_mut() {
                        usage.first_token_ms =
                            timing.get("firstTokenMs").and_then(Value::as_u64);
                        usage.decode_ms = timing.get("decodeMs").and_then(Value::as_u64);
                        usage.duration_ms = timing.get("durationMs").and_then(Value::as_u64);
                    }
                }
                let stop_reason = event
                    .data
                    .get("stopReason")
                    .and_then(Value::as_str)
                    .unwrap_or("stop")
                    .to_string();
                items.push(TranscriptItem::Assistant {
                    text,
                    thinking,
                    timestamp: event.time,
                    tools,
                    stop_reason,
                    error: None,
                    usage,
                });
                last_assistant = Some(items.len() - 1);
            }
            "tool/result" => {
                let Some(value) = event.data.get("message") else {
                    continue;
                };
                let Ok(message) = serde_json::from_value::<Message>(value.clone()) else {
                    continue;
                };
                let Message::Tool {
                    content,
                    tool_call_id,
                    is_error,
                    ..
                } = &message
                else {
                    continue;
                };
                let text = content
                    .iter()
                    .filter_map(ContentBlock::as_text)
                    .collect::<Vec<_>>()
                    .join("\n");
                if let Some(target) = last_assistant.and_then(|index| match &mut items[index] {
                    TranscriptItem::Assistant { tools, .. } => {
                        tools.iter_mut().find(|tool| tool.id == *tool_call_id)
                    }
                    _ => None,
                }) {
                    target.content = Some(text);
                    target.is_error = *is_error;
                    target.details = event.data.get("meta").cloned();
                }
            }
            _ => {}
        }
    }

    json!({
        "messages": items,
        "schedules": schedules,
    })
}

fn split_attachments(content: &[ContentBlock]) -> (String, Vec<AttachmentRef>) {
    let mut text = String::new();
    let mut attachments = Vec::new();
    for block in content {
        match block {
            ContentBlock::Text { text: value } => {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(value);
            }
            ContentBlock::Image { attachment, .. } => {
                let path = attachment
                    .path
                    .clone()
                    .unwrap_or_else(|| attachment.id.clone());
                let name = std::path::Path::new(&path)
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| attachment.id.clone());
                attachments.push(AttachmentRef { name, path });
            }
            ContentBlock::File { attachment } => {
                let path = attachment
                    .path
                    .clone()
                    .unwrap_or_else(|| attachment.id.clone());
                let name = std::path::Path::new(&path)
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| attachment.id.clone());
                attachments.push(AttachmentRef { name, path });
            }
            _ => {}
        }
    }
    (text, attachments)
}

fn parse_reminder(text: &str) -> Option<Value> {
    let start = text.find("<schedule-reminder>")?;
    let end = text.find("</schedule-reminder>")? + "</schedule-reminder>".len();
    let body = &text[start..end];
    let title = text
        .find("<title>")
        .and_then(|index| text[index + 7..].find("</title>").map(|end| (index + 7, index + 7 + end)))
        .map(|(start, end)| text[start..end].to_string())
        .unwrap_or_default();
    Some(json!({ "body": body, "title": title }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminders_are_extracted_from_the_text() {
        let reminder = parse_reminder(
            "before <schedule-reminder><title>Standup</title>body</schedule-reminder> after",
        )
        .unwrap();
        assert_eq!(reminder["title"], "Standup");
    }
}
