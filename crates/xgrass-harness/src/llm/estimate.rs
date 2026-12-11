//! Character-density token estimates for the context occupancy panel.
//!
//! These are not billed tokens. They only split the last request into the
//! three composition rows DeepSeek Harness shows: system prompt, tool schemas,
//! and conversation messages.

use super::types::{ContentBlock, Message, ToolSchema};

/// One token per four characters, matching DSH `CHARS_PER_TOKEN`.
const CHARS_PER_TOKEN: usize = 4;
/// Per content-block overhead, matching DSH `BLOCK_OVERHEAD`.
const BLOCK_OVERHEAD: u64 = 4;
/// Per-message role overhead, matching DSH `ROLE_OVERHEAD`.
const ROLE_OVERHEAD: u64 = 4;

/// Ceil-divide a character count into estimated tokens.
pub fn estimate_chars(len: usize) -> u64 {
    if len == 0 {
        0
    } else {
        ((len + CHARS_PER_TOKEN - 1) / CHARS_PER_TOKEN) as u64
    }
}

/// System-prompt estimate: density of the rendered text plus one role.
pub fn estimate_system_prompt(text: &str) -> u64 {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        0
    } else {
        estimate_chars(trimmed.len()) + ROLE_OVERHEAD
    }
}

/// Tool-definition estimate: density of the JSON schemas plus one block.
pub fn estimate_tools(tools: &[ToolSchema]) -> u64 {
    if tools.is_empty() {
        return 0;
    }
    let json = serde_json::to_string(tools).unwrap_or_default();
    estimate_chars(json.len()) + BLOCK_OVERHEAD
}

fn estimate_attachment_name(attachment: &super::types::AttachmentRef) -> usize {
    attachment
        .path
        .as_deref()
        .or(attachment.media_type.as_deref())
        .unwrap_or(attachment.id.as_str())
        .len()
}

fn estimate_content(blocks: &[ContentBlock]) -> u64 {
    blocks
        .iter()
        .map(|block| match block {
            ContentBlock::Text { text } | ContentBlock::Reasoning { text } => {
                estimate_chars(text.len()) + BLOCK_OVERHEAD
            }
            ContentBlock::ToolCall {
                name, arguments, ..
            } => estimate_chars(name.len()) + estimate_chars(arguments.len()) + BLOCK_OVERHEAD,
            ContentBlock::Image { attachment, .. } | ContentBlock::File { attachment } => {
                estimate_chars(estimate_attachment_name(attachment)) + BLOCK_OVERHEAD
            }
            ContentBlock::ToolAddition { tool_name } | ContentBlock::ToolRemoval { tool_name } => {
                estimate_chars(tool_name.len()) + BLOCK_OVERHEAD
            }
        })
        .sum()
}

/// One conversation message, excluding the system prompt itself.
pub fn estimate_message(message: &Message) -> u64 {
    if message.role() == "system" {
        estimate_system_prompt(&message.text("\n"))
    } else {
        estimate_content(message.content()) + ROLE_OVERHEAD
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn empty_inputs_are_zero() {
        assert_eq!(estimate_chars(0), 0);
        assert_eq!(estimate_system_prompt(""), 0);
        assert_eq!(estimate_system_prompt("   "), 0);
        assert_eq!(estimate_tools(&[]), 0);
    }

    #[test]
    fn density_ceils_and_adds_overhead() {
        assert_eq!(estimate_chars(4), 1);
        assert_eq!(estimate_chars(5), 2);
        assert_eq!(estimate_system_prompt("abcd"), 5);
        assert_eq!(estimate_message(&Message::user("abcd")), 9);
    }

    #[test]
    fn tools_follow_serialized_length() {
        let tools = vec![ToolSchema::new("x", "d", json!({}))];
        let json = serde_json::to_string(&tools).unwrap();
        assert_eq!(estimate_tools(&tools), estimate_chars(json.len()) + 4);
    }
}
