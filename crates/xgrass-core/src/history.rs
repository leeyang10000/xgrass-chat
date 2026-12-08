//! Convert the agent transcript into the settled transcript the UI renders.

use rpi_agent::AgentMessage;
use rpi_ai::types::{Content, StopReason, UserContent};
use serde::Serialize;
use serde_json::{json, Value};

use crate::schedule::ScheduleRecord;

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

/// Token totals for one assistant message. Timing is live-only, so a reloaded
/// transcript shows the usage numbers without first-token/decode figures.
/// `input_tokens` is the uncached bucket; the cache buckets and billed total
/// are copied verbatim from `assistant.usage` (never re-subtracted).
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

pub fn build(messages: &[AgentMessage], schedules: &[ScheduleRecord]) -> Value {
    let mut items: Vec<TranscriptItem> = Vec::new();
    let mut last_assistant: Option<usize> = None;

    for message in messages {
        match message {
            AgentMessage::User(user) => {
                let (text, attachments) = split_attachments(&user_text(&user.content));
                let reminder = parse_reminder(&text);
                items.push(TranscriptItem::User {
                    text,
                    timestamp: user.timestamp,
                    attachments,
                    reminder,
                });
            }
            AgentMessage::Assistant(assistant) => {
                let mut text = String::new();
                let mut thinking = String::new();
                let mut tools = Vec::new();
                for block in &assistant.content {
                    match block {
                        Content::Text(value) => text.push_str(&value.text),
                        Content::Thinking(value) => thinking.push_str(&value.thinking),
                        Content::ToolCall(call) => tools.push(ToolItem {
                            id: call.id.clone(),
                            name: call.name.clone(),
                            args: call.arguments.clone(),
                            content: None,
                            is_error: false,
                            details: None,
                        }),
                        Content::Image(_) => {}
                    }
                }
                let stop_reason = match assistant.stop_reason {
                    StopReason::Pending => "pending",
                    StopReason::Stop => "stop",
                    StopReason::Length => "length",
                    StopReason::ToolUse => "tool_use",
                    StopReason::Deferred => "deferred",
                    StopReason::Error => "error",
                    StopReason::Aborted => "aborted",
                }
                .to_string();
                let input_tokens = assistant.usage.input.max(0) as u64;
                let cache_read_tokens = assistant.usage.cache_read.max(0) as u64;
                let cache_write_tokens = assistant.usage.cache_write.max(0) as u64;
                let output_tokens = assistant.usage.output.max(0) as u64;
                let total_tokens = if assistant.usage.total_tokens > 0 {
                    assistant.usage.total_tokens as u64
                } else {
                    input_tokens + cache_read_tokens + cache_write_tokens + output_tokens
                };
                let has_usage = input_tokens > 0
                    || cache_read_tokens > 0
                    || cache_write_tokens > 0
                    || output_tokens > 0
                    || total_tokens > 0;
                let usage = has_usage.then_some(UsageView {
                    input_tokens,
                    cache_read_tokens: (cache_read_tokens > 0).then_some(cache_read_tokens),
                    cache_write_tokens: (cache_write_tokens > 0).then_some(cache_write_tokens),
                    total_tokens,
                    output_tokens,
                });
                items.push(TranscriptItem::Assistant {
                    text,
                    thinking,
                    timestamp: assistant.timestamp,
                    tools,
                    stop_reason,
                    error: assistant.error_message.clone(),
                    usage,
                });
                last_assistant = Some(items.len() - 1);
            }
            AgentMessage::ToolResult(result) => {
                let text = result
                    .content
                    .iter()
                    .filter_map(|block| match block {
                        Content::Text(value) => Some(value.text.clone()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                let target = last_assistant.and_then(|index| match &mut items[index] {
                    TranscriptItem::Assistant { tools, .. } => {
                        tools.iter_mut().find(|tool| tool.id == result.tool_call_id)
                    }
                    _ => None,
                });
                if let Some(tool) = target {
                    tool.content = Some(text);
                    tool.is_error = result.is_error;
                    tool.details = result.details.clone();
                }
            }
            AgentMessage::Custom(_) => {}
        }
    }

    json!({
        "messages": items,
        "schedules": schedules,
    })
}

fn user_text(content: &UserContent) -> String {
    match content {
        UserContent::Text(text) => text.clone(),
        UserContent::Blocks(blocks) => blocks
            .iter()
            .filter_map(|block| match block {
                Content::Text(value) => Some(value.text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// Strip the `[attachments]` listing the composer appends and return the
/// readable user text plus the files it referenced.
fn split_attachments(text: &str) -> (String, Vec<AttachmentRef>) {
    const MARKER: &str = "\n[attachments]\n";
    let Some(index) = text.find(MARKER) else {
        return (text.to_string(), Vec::new());
    };
    let body = text[..index].trim_end().to_string();
    let mut attachments = Vec::new();
    for line in text[index + MARKER.len()..].lines() {
        let Some(rest) = line.trim().strip_prefix("- ") else {
            continue;
        };
        let Some((name, path)) = rest.split_once(" -> ") else {
            continue;
        };
        attachments.push(AttachmentRef {
            name: name.trim().to_string(),
            path: path.trim().to_string(),
        });
    }
    (body, attachments)
}

fn parse_reminder(text: &str) -> Option<Value> {
    if !text.starts_with("[SCHEDULE REMINDER]") {
        return None;
    }
    let mut schedule_id = None;
    let mut occurrence_at = None;
    let mut prompt = None;
    for line in text.lines().skip(1) {
        if let Some(value) = line.strip_prefix("schedule_id:") {
            schedule_id = Some(value.trim().to_string());
        } else if let Some(value) = line.strip_prefix("occurrence_at:") {
            occurrence_at = Some(value.trim().to_string());
        } else if let Some(value) = line.strip_prefix("reminder_prompt:") {
            prompt = Some(value.trim().to_string());
        }
    }
    Some(json!({
        "scheduleId": schedule_id,
        "occurrenceAt": occurrence_at,
        "prompt": prompt,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_the_attachment_listing_from_user_text() {
        let text = "看看这个\n[attachments]\n- note.txt -> C:\\data\\note.txt\n- pic.png -> C:\\data\\pic.png";
        let (body, attachments) = split_attachments(text);
        assert_eq!(body, "看看这个");
        assert_eq!(attachments.len(), 2);
        assert_eq!(attachments[0].name, "note.txt");
        assert_eq!(attachments[0].path, "C:\\data\\note.txt");
        assert_eq!(attachments[1].name, "pic.png");
    }

    #[test]
    fn leaves_plain_user_text_unchanged() {
        let (body, attachments) = split_attachments("只有文字");
        assert_eq!(body, "只有文字");
        assert!(attachments.is_empty());
    }

    #[test]
    fn assistant_usage_uses_camel_case_and_keeps_cache_buckets() {
        let json = serde_json::to_value(&UsageView {
            input_tokens: 16_274,
            cache_read_tokens: Some(1_200),
            cache_write_tokens: Some(30),
            total_tokens: 17_806,
            output_tokens: 302,
        })
        .unwrap();
        assert_eq!(json["inputTokens"], 16274);
        assert_eq!(json["cacheReadTokens"], 1200);
        assert_eq!(json["cacheWriteTokens"], 30);
        assert_eq!(json["totalTokens"], 17806);
        assert_eq!(json["outputTokens"], 302);
        assert!(json.get("input_tokens").is_none());
    }

    #[test]
    fn zero_cache_buckets_are_omitted() {
        let json = serde_json::to_value(&UsageView {
            input_tokens: 10,
            cache_read_tokens: None,
            cache_write_tokens: None,
            total_tokens: 12,
            output_tokens: 2,
        })
        .unwrap();
        assert!(json.get("cacheReadTokens").is_none());
        assert!(json.get("cacheWriteTokens").is_none());
        assert_eq!(json["totalTokens"], 12);
    }
}
