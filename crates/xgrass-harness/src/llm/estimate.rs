//! Character-density token estimates for the context occupancy panel.
//!
//! These are not billed tokens. They split the last request into the
//! composition rows Cursor shows: system prompt, tool schemas, skills, MCP
//! tools, subagent definitions, and conversation messages.

use super::types::{ContentBlock, Message, TokenUsage, ToolSchema};

/// One token per four characters, matching DSH `CHARS_PER_TOKEN`.
const CHARS_PER_TOKEN: usize = 4;
/// Per content-block overhead, matching DSH `BLOCK_OVERHEAD`.
const BLOCK_OVERHEAD: u64 = 4;
/// Per-message role overhead, matching DSH `ROLE_OVERHEAD`.
const ROLE_OVERHEAD: u64 = 4;

/// Rendered skills catalog wrapper written by `format_skills_for_system_prompt`.
const SKILLS_TAG: &str = "<available_skills>";
/// Closing tag of the `<system-reminder>` wrapper around the skills catalog.
const SKILLS_WRAPPER_CLOSE: &str = "</system-reminder>";
/// Suffix introducing the lead orchestration paragraph in `build_runtime`.
const SUBAGENT_MARKER: &str = "\n\ntool:orchestrator\n";
/// Suffix introducing the Plan-mode policy section.
const PLAN_MARKER: &str = "\n\n## Plan mode";

/// MCP resource schemas that do not carry the `mcp__` prefix.
const MCP_RESOURCE_TOOLS: [&str; 3] = [
    "list_mcp_resources",
    "list_mcp_resource_templates",
    "read_mcp_resource",
];

/// Lead orchestration schemas declared on the parent agent only.
const SUBAGENT_TOOLS: [&str; 5] = [
    "agent_class",
    "sub_agent",
    "dispatch_task",
    "send_subagent",
    "read_work_models",
];

/// Rendered system prompt split into the two rows that live inside it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SystemPromptBreakdown {
    /// Identity, workspace, permission, tool usage, runtime, knowledge base,
    /// the jobs suffix, and the Plan-mode policy.
    pub system_tokens: u64,
    /// The `<available_skills>` catalog.
    pub skills_tokens: u64,
    /// The `tool:subagent` paragraph.
    pub subagent_tokens: u64,
}

/// Tool schemas split by owner.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ToolBreakdown {
    /// Ordinary tools (including `skill`).
    pub tools_tokens: u64,
    /// `mcp__*` and MCP resource tools.
    pub mcp_tokens: u64,
    /// Subagent control tools.
    pub subagent_tokens: u64,
}

/// Ceil-divide a character count into estimated tokens.
pub fn estimate_chars(len: usize) -> u64 {
    if len == 0 {
        0
    } else {
        ((len + CHARS_PER_TOKEN - 1) / CHARS_PER_TOKEN) as u64
    }
}

/// Density of a rendered text span, without adding a role or block overhead.
pub fn estimate_text(text: &str) -> u64 {
    estimate_chars(text.trim().len())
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

fn is_mcp_tool(name: &str) -> bool {
    name.starts_with("mcp__") || MCP_RESOURCE_TOOLS.contains(&name)
}

fn is_subagent_tool(name: &str) -> bool {
    SUBAGENT_TOOLS.contains(&name)
}

/// Estimate the ordinary, MCP, and subagent tool schemas separately.
///
/// `estimate_tools` runs over each subset, so every non-empty group keeps the
/// same JSON-density and per-block overhead as the old single blob.
pub fn estimate_tool_breakdown(tools: &[ToolSchema]) -> ToolBreakdown {
    let mut regular = Vec::new();
    let mut mcp = Vec::new();
    let mut subagent = Vec::new();
    for tool in tools {
        if is_mcp_tool(&tool.name) {
            mcp.push(tool.clone());
        } else if is_subagent_tool(&tool.name) {
            subagent.push(tool.clone());
        } else {
            regular.push(tool.clone());
        }
    }
    ToolBreakdown {
        tools_tokens: estimate_tools(&regular),
        mcp_tokens: estimate_tools(&mcp),
        subagent_tokens: estimate_tools(&subagent),
    }
}

/// Peel the skills catalog and subagent paragraph out of the rendered system
/// prompt. Jobs and Plan-mode stay in the system row.
pub fn estimate_system_prompt_breakdown(text: &str) -> SystemPromptBreakdown {
    let mut remainder = text.to_string();
    let skills_tokens = take_skills_section(&mut remainder);
    let subagent_tokens = take_subagent_section(&mut remainder);
    SystemPromptBreakdown {
        system_tokens: estimate_system_prompt(&remainder),
        skills_tokens,
        subagent_tokens,
    }
}

/// Remove the first `<system-reminder><available_skills>…</system-reminder>`
/// wrapper (and the blank line before it) and return its estimated size.
fn take_skills_section(text: &mut String) -> u64 {
    let Some(available) = text.find(SKILLS_TAG) else {
        return 0;
    };
    let Some(reminder) = text[..available].rfind("<system-reminder>") else {
        return 0;
    };
    let Some(relative_close) = text[available..].find(SKILLS_WRAPPER_CLOSE) else {
        return 0;
    };
    let start = text[..reminder]
        .trim_end_matches(|c| c == '\n' || c == '\r')
        .len();
    let end = available + relative_close + SKILLS_WRAPPER_CLOSE.len();
    let section = text[start..end].to_string();
    text.replace_range(start..end, "");
    estimate_text(&section)
}

/// Remove the `tool:subagent` paragraph and return its estimated size. The
/// paragraph ends at the Plan-mode suffix when that is present.
fn take_subagent_section(text: &mut String) -> u64 {
    let Some(start) = text.find(SUBAGENT_MARKER) else {
        return 0;
    };
    let end = text[start..]
        .find(PLAN_MARKER)
        .map(|offset| start + offset)
        .unwrap_or(text.len());
    let section = text[start..end].to_string();
    text.replace_range(start..end, "");
    estimate_text(&section)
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

pub(crate) fn is_cjk(ch: char) -> bool {
    matches!(
        ch,
        '\u{3400}'..='\u{9FFF}'
            | '\u{3040}'..='\u{30FF}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{2A6DF}'
    )
}

/// Incremental counterpart of [`estimate_completion_tokens`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompletionTokenCounter {
    cjk: u64,
    other: u64,
}

impl CompletionTokenCounter {
    /// Fold one streamed span into the running totals.
    pub fn push(&mut self, text: &str) {
        for ch in text.chars() {
            if is_cjk(ch) {
                self.cjk += 1;
            } else if !ch.is_whitespace() {
                self.other += 1;
            }
        }
    }

    /// Current CJK-aware completion-token estimate.
    pub fn tokens(&self) -> u64 {
        (self.cjk * 2 + 2) / 3 + (self.other + 3) / 4
    }
}

/// Streamed-completion density. CJK is counted denser than occupancy's
/// 4-chars-per-token rule so thinking-only retries are not undercounted.
pub fn estimate_completion_tokens(text: &str) -> u64 {
    let mut counter = CompletionTokenCounter::default();
    counter.push(text);
    counter.tokens()
}

/// Fallback usage when a provider closes a stream without a usage trailer.
/// `reasoning_chars` covers thinking that never landed in assembled blocks.
pub fn estimate_completion_usage(content: &[ContentBlock], reasoning_chars: usize) -> TokenUsage {
    let mut reasoning_text = String::new();
    let mut visible_text = String::new();
    for block in content {
        match block {
            ContentBlock::Reasoning { text } => reasoning_text.push_str(text),
            ContentBlock::Text { text } => visible_text.push_str(text),
            ContentBlock::ToolCall { arguments, .. } => visible_text.push_str(arguments),
            _ => {}
        }
    }
    let reasoning = estimate_completion_tokens(&reasoning_text)
        .max(estimate_chars(reasoning_chars));
    let visible = estimate_completion_tokens(&visible_text);
    TokenUsage {
        output_tokens: visible,
        reasoning_tokens: (reasoning > 0).then_some(reasoning),
        ..TokenUsage::zero()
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
        assert_eq!(
            estimate_system_prompt_breakdown(""),
            SystemPromptBreakdown::default()
        );
        assert_eq!(estimate_tool_breakdown(&[]), ToolBreakdown::default());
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

    #[test]
    fn system_suffixes_are_peeled_from_the_base_prompt() {
        let base = "You are a test.";
        let skills = "\n\n<system-reminder>\n<available_skills>\n- `review`: Review code\n</available_skills>\n</system-reminder>".to_string();
        let jobs = "\n\ntool:jobs\ntool:jobs\nTrack jobs.";
        let subagent = "\n\ntool:orchestrator\nDelegate a task. You are the lead.";
        let plan = "\n\n## Plan mode\nPlan mode is active.";
        let prompt = format!("{base}{skills}{jobs}{subagent}{plan}");

        let parts = estimate_system_prompt_breakdown(&prompt);
        assert_eq!(parts.skills_tokens, estimate_text(&skills));
        assert_eq!(parts.subagent_tokens, estimate_text(&subagent));
        assert_eq!(
            parts.system_tokens,
            estimate_system_prompt(&format!("{base}{jobs}{plan}"))
        );
        assert!(parts.skills_tokens > 0);
        assert!(parts.subagent_tokens > 0);
    }

    #[test]
    fn a_prompt_without_suffixes_stays_one_system_row() {
        let parts = estimate_system_prompt_breakdown("You are a test.");
        assert_eq!(
            parts.system_tokens,
            estimate_system_prompt("You are a test.")
        );
        assert_eq!(parts.skills_tokens, 0);
        assert_eq!(parts.subagent_tokens, 0);
    }

    #[test]
    fn incremental_counter_matches_one_shot() {
        let text = "hello 世界 abcdefgh";
        let mut counter = CompletionTokenCounter::default();
        counter.push("hello ");
        counter.push("世界 ");
        counter.push("abcdefgh");
        assert_eq!(counter.tokens(), estimate_completion_tokens(text));
    }

    #[test]
    fn completion_usage_counts_thinking_only_streams() {
        let content = vec![ContentBlock::reasoning("abcdefghijklmnop")];
        let usage = estimate_completion_usage(&content, 0);
        assert_eq!(usage.output_tokens, 0);
        assert_eq!(usage.reasoning_tokens, Some(4));
        assert_eq!(usage.billed_output(), 4);
    }

    #[test]
    fn completion_usage_uses_reasoning_char_floor() {
        let usage = estimate_completion_usage(&[], 16);
        assert_eq!(usage.reasoning_tokens, Some(4));
        assert_eq!(usage.billed_output(), 4);
    }

    #[test]
    fn tool_names_split_into_regular_mcp_and_subagent_rows() {
        let tools = vec![
            ToolSchema::new("read", "read a file", json!({})),
            ToolSchema::new("skill", "load a skill", json!({})),
            ToolSchema::new("mcp__server__tool", "mcp tool", json!({})),
            ToolSchema::new("read_mcp_resource", "mcp resource", json!({})),
            ToolSchema::new("dispatch_task", "dispatch", json!({})),
            ToolSchema::new("send_subagent", "send", json!({})),
        ];
        let breakdown = estimate_tool_breakdown(&tools);
        let regular = vec![tools[0].clone(), tools[1].clone()];
        let mcp = vec![tools[2].clone(), tools[3].clone()];
        let subagent = vec![tools[4].clone(), tools[5].clone()];
        assert_eq!(breakdown.tools_tokens, estimate_tools(&regular));
        assert_eq!(breakdown.mcp_tokens, estimate_tools(&mcp));
        assert_eq!(breakdown.subagent_tokens, estimate_tools(&subagent));
        // Each non-empty subset carries its own block overhead, so the rows
        // can overshoot the single-blob estimate by two blocks and the
        // per-subset ceiling can add at most two more tokens.
        let sum = breakdown.tools_tokens + breakdown.mcp_tokens + breakdown.subagent_tokens;
        let single = estimate_tools(&tools) + 2 * BLOCK_OVERHEAD;
        assert!(sum >= single);
        assert!(sum <= single + 2);
    }
}
