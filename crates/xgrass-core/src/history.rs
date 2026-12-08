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

/// Sidecar custom-message role for timing fields `rpi_ai::Usage` cannot store.
/// Must match the role `stamp_run_metrics` writes.
pub(crate) const USAGE_CUSTOM_ROLE: &str = "xgrass.usage";

/// Token totals and route/timing for one assistant message. Token buckets live
/// on `assistant.usage`; provider/model/TTFT/decode/duration are restored from
/// the message itself and the `xgrass.usage` sidecar so a reload matches the
/// live popover.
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
                // Every assistant row carries usage, even all zeros, so the
                // settled row always has a chip to show.
                let usage = Some(UsageView {
                    input_tokens,
                    cache_read_tokens: (cache_read_tokens > 0).then_some(cache_read_tokens),
                    cache_write_tokens: (cache_write_tokens > 0).then_some(cache_write_tokens),
                    total_tokens,
                    output_tokens,
                    provider: nonempty(&assistant.provider),
                    model: nonempty(&assistant.model),
                    first_token_ms: None,
                    decode_ms: None,
                    duration_ms: None,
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
            AgentMessage::Custom(custom) if custom.role == USAGE_CUSTOM_ROLE => {
                if let Some(index) = last_assistant {
                    if let TranscriptItem::Assistant {
                        usage: Some(usage), ..
                    } = &mut items[index]
                    {
                        overlay_usage(usage, &custom.data);
                    }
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

fn nonempty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn overlay_usage(usage: &mut UsageView, data: &Value) {
    if let Some(value) = data
        .get("provider")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        usage.provider = Some(value.to_string());
    }
    if let Some(value) = data
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        usage.model = Some(value.to_string());
    }
    if let Some(ms) = data.get("firstTokenMs").and_then(Value::as_u64) {
        usage.first_token_ms = Some(ms);
    }
    if let Some(ms) = data.get("decodeMs").and_then(Value::as_u64) {
        usage.decode_ms = Some(ms);
    }
    if let Some(ms) = data.get("durationMs").and_then(Value::as_u64) {
        usage.duration_ms = Some(ms);
    }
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
            provider: Some("opencode-go".into()),
            model: Some("deepseek-v4.1-flash".into()),
            first_token_ms: Some(1_650),
            decode_ms: Some(2_360),
            duration_ms: Some(4_010),
        })
        .unwrap();
        assert_eq!(json["inputTokens"], 16274);
        assert_eq!(json["cacheReadTokens"], 1200);
        assert_eq!(json["cacheWriteTokens"], 30);
        assert_eq!(json["totalTokens"], 17806);
        assert_eq!(json["outputTokens"], 302);
        assert_eq!(json["provider"], "opencode-go");
        assert_eq!(json["model"], "deepseek-v4.1-flash");
        assert_eq!(json["firstTokenMs"], 1650);
        assert_eq!(json["decodeMs"], 2360);
        assert_eq!(json["durationMs"], 4010);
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
            provider: None,
            model: None,
            first_token_ms: None,
            decode_ms: None,
            duration_ms: None,
        })
        .unwrap();
        assert!(json.get("cacheReadTokens").is_none());
        assert!(json.get("cacheWriteTokens").is_none());
        assert_eq!(json["totalTokens"], 12);
    }

    #[test]
    fn history_build_restores_route_and_timing() {
        use rpi_agent::CustomMessage;
        use rpi_ai::types::{Api, AssistantMessage, UserContent, UserMessage};

        let mut assistant = AssistantMessage::empty(
            Api::OpenaiCompletions,
            "opencode-go",
            "deepseek-v4.1-flash",
            8,
        );
        assistant.usage.input = 670;
        assistant.usage.cache_read = 8_320;
        assistant.usage.output = 164;
        assistant.usage.total_tokens = 9_154;
        let messages = vec![
            AgentMessage::User(UserMessage::new(UserContent::Text("hi".into()), 1)),
            AgentMessage::Assistant(Box::new(assistant)),
            AgentMessage::Custom(CustomMessage::new(
                USAGE_CUSTOM_ROLE,
                Vec::new(),
                json!({
                    "firstTokenMs": 1650,
                    "decodeMs": 2360,
                    "durationMs": 4010,
                }),
                8,
            )),
        ];

        let json = build(&messages, &[]);
        let usage = &json["messages"][1]["usage"];
        assert_eq!(usage["provider"], "opencode-go");
        assert_eq!(usage["model"], "deepseek-v4.1-flash");
        assert_eq!(usage["inputTokens"], 670);
        assert_eq!(usage["cacheReadTokens"], 8320);
        assert_eq!(usage["outputTokens"], 164);
        assert_eq!(usage["firstTokenMs"], 1650);
        assert_eq!(usage["decodeMs"], 2360);
        assert_eq!(usage["durationMs"], 4010);
    }
}
