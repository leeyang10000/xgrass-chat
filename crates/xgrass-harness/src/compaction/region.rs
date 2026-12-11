//! Surface measurement and compactable-range selection.
//!
//! The surface is the ordered list of message-producing log seqs. Selection
//! keeps a priced recent tail verbatim and never cuts through an assistant
//! tool-call / tool-result pair.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::llm::estimate::{estimate_message, estimate_system_prompt, estimate_tools};
use crate::llm::{ContentBlock, Message, ToolSchema};
use crate::session::{Session, SessionEvent};

/// One surface node with its heuristic token price.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceNode {
    pub seq: u64,
    pub tokens: u64,
    /// The protected initial `system/message` node.
    pub system: bool,
}

/// Heuristic pressure of one request: system prompt, tools JSON, and every
/// non-system surface message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Measurement {
    pub total_tokens: u64,
    pub system_tokens: u64,
    pub tools_tokens: u64,
    pub message_tokens: u64,
    pub nodes: Vec<SurfaceNode>,
}

/// One inclusive surface span to replace with a checkpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Range {
    pub start: u64,
    pub end: u64,
    pub shadowed: Vec<u64>,
    pub shadowed_tokens: u64,
}

/// Derive the model message carried by one surface-producing event.
pub fn event_message(event: &SessionEvent) -> Option<Message> {
    let value: &Value = match event.kind.as_str() {
        "user/message" => &event.data,
        "system/message" | "developer/message" | "assistant/message" => {
            event.data.get("message")?
        }
        "tool/result" => event.data.get("message")?,
        _ => return None,
    };
    serde_json::from_value(value.clone()).ok()
}

fn is_message_event(kind: &str) -> bool {
    matches!(
        kind,
        "user/message"
            | "system/message"
            | "developer/message"
            | "assistant/message"
            | "tool/result"
    )
}

/// Price the current surface against a request carrying `system_prompt` and
/// `tools`.
pub fn measure(session: &Session, system_prompt: &str, tools: &[ToolSchema]) -> Measurement {
    let system_tokens = estimate_system_prompt(system_prompt);
    let tools_tokens = estimate_tools(tools);
    let mut nodes = Vec::new();
    let mut message_tokens = 0u64;
    for seq in session.surface() {
        let Some(event) = session.events().get(*seq as usize) else {
            continue;
        };
        if !is_message_event(&event.kind) {
            continue;
        }
        let Some(message) = event_message(event) else {
            continue;
        };
        if message.role() == "system" && message.content().is_empty() {
            continue;
        }
        let tokens = estimate_message(&message);
        let system = event.kind == "system/message";
        if !system {
            message_tokens += tokens;
        }
        nodes.push(SurfaceNode {
            seq: *seq,
            tokens,
            system,
        });
    }
    Measurement {
        total_tokens: system_tokens + tools_tokens + message_tokens,
        system_tokens,
        tools_tokens,
        message_tokens,
        nodes,
    }
}

/// Count open tool calls before one surface seq. A balanced boundary has none,
/// so replacing the span cannot split a call from its result.
fn open_tool_calls_before(session: &Session, cutoff: u64) -> usize {
    let mut open: BTreeSet<String> = BTreeSet::new();
    for seq in session.surface() {
        if *seq >= cutoff {
            break;
        }
        let Some(event) = session.events().get(*seq as usize) else {
            continue;
        };
        match event.kind.as_str() {
            "assistant/message" => {
                if let Some(message) = event_message(event) {
                    for block in message.content() {
                        if let ContentBlock::ToolCall { id, .. } = block {
                            open.insert(id.clone());
                        }
                    }
                }
            }
            "tool/result" => {
                if let Some(Message::Tool { tool_call_id, .. }) = event_message(event) {
                    open.remove(&tool_call_id);
                }
            }
            _ => {}
        }
    }
    open.len()
}

/// Whether replacing the surface up to (but excluding) `seq` is safe.
pub fn balanced_before(session: &Session, seq: u64) -> bool {
    open_tool_calls_before(session, seq) == 0
}

/// Select the oldest balanced span whose removal still leaves a priced recent
/// tail. The protected initial system node is never inside the range.
pub fn select_compactable_range(
    session: &Session,
    measurement: &Measurement,
    retain_tokens: u64,
) -> Option<Range> {
    let nodes = &measurement.nodes;
    if nodes.is_empty() {
        return None;
    }
    // Skip any leading system node; every later system node is a hard boundary
    // as well, so a session whose system prompt landed at the tail (the first
    // turn admits its user message before the prompt is logged) never shadows it.
    let mut first_idx = 0;
    while first_idx < nodes.len() && nodes[first_idx].system {
        first_idx += 1;
    }
    if first_idx >= nodes.len() {
        return None;
    }
    // A protected start that is itself unbalanced (a session beginning with a
    // tool result) cannot be compacted safely.
    if !balanced_before(session, nodes[first_idx].seq) {
        return None;
    }

    let mut accumulated = 0u64;
    let mut keep_from = nodes.len();
    for index in (0..nodes.len()).rev() {
        accumulated = accumulated.saturating_add(nodes[index].tokens);
        keep_from = index;
        if accumulated >= retain_tokens {
            break;
        }
    }
    if let Some(offset) = nodes[first_idx..keep_from]
        .iter()
        .position(|node| node.system)
    {
        keep_from = first_idx + offset;
    }
    if keep_from <= first_idx {
        return None;
    }
    while keep_from > first_idx && !balanced_before(session, nodes[keep_from].seq) {
        keep_from -= 1;
    }
    if keep_from <= first_idx {
        return None;
    }

    let shadowed: Vec<u64> = nodes[first_idx..keep_from]
        .iter()
        .map(|node| node.seq)
        .collect();
    let shadowed_tokens = nodes[first_idx..keep_from]
        .iter()
        .map(|node| node.tokens)
        .sum();
    Some(Range {
        start: *shadowed.first()?,
        end: *shadowed.last()?,
        shadowed,
        shadowed_tokens,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::Message;
    use crate::session::{SessionHeader, SessionStoreConfig, SurfaceOp};
    use serde_json::json;

    fn temp_session(name: &str) -> Session {
        let root = std::env::temp_dir().join(format!(
            "xgrass-compaction-{name}-{}-{}",
            std::process::id(),
            crate::session::now_ms()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let config = SessionStoreConfig::new(root.join("sessions"));
        Session::create(config, SessionHeader::new("s1", None)).unwrap()
    }

    fn push(session: &mut Session, kind: &str, message: &Message) {
        let value = if kind == "user/message" {
            serde_json::to_value(message).unwrap()
        } else {
            json!({ "message": message })
        };
        session
            .append_surface(kind, value, SurfaceOp::Append)
            .unwrap();
    }

    #[test]
    fn selection_keeps_the_system_head_and_recent_tail() {
        let mut session = temp_session("select");
        push(&mut session, "system/message", &Message::system("prompt"));
        for index in 0..6 {
            push(
                &mut session,
                "user/message",
                &Message::user(format!("u{index}")),
            );
        }
        let measurement = measure(&session, "prompt", &[]);
        let range = select_compactable_range(&session, &measurement, 18).unwrap();
        assert!(!range.shadowed.contains(&0));
        assert_eq!(range.shadowed.len(), 4);
        assert_eq!(range.start, 1);
        assert_eq!(range.end, 4);
    }

    #[test]
    fn a_cut_never_splits_a_tool_pair() {
        let mut session = temp_session("pair");
        push(&mut session, "system/message", &Message::system("prompt"));
        push(&mut session, "user/message", &Message::user("go"));
        push(
            &mut session,
            "assistant/message",
            &Message::assistant(
                vec![ContentBlock::ToolCall {
                    id: "c1".into(),
                    name: "read".into(),
                    arguments: "{}".into(),
                }],
                "p",
                "m",
            ),
        );
        push(
            &mut session,
            "tool/result",
            &Message::tool_result("c1", vec![ContentBlock::text("ok")], false),
        );
        push(&mut session, "user/message", &Message::user("next"));
        let measurement = measure(&session, "prompt", &[]);
        // Retaining only the last two nodes would cut inside the pair; the
        // selection walks back to the user message before it.
        let range = select_compactable_range(&session, &measurement, 12).unwrap();
        assert_eq!(range.end, 1);
        assert_eq!(range.shadowed, vec![1]);
    }

    #[test]
    fn a_tail_system_prompt_is_never_shadowed() {
        let mut session = temp_session("tail-system");
        push(&mut session, "user/message", &Message::user("first"));
        push(&mut session, "user/message", &Message::user("second"));
        push(&mut session, "system/message", &Message::system("prompt"));
        let measurement = measure(&session, "prompt", &[]);
        let range = select_compactable_range(&session, &measurement, 0).unwrap();
        assert_eq!(range.shadowed, vec![0, 1]);
        assert!(!range.shadowed.contains(&2));
    }

    #[test]
    fn an_empty_surface_has_no_range() {
        let session = temp_session("empty");
        let measurement = measure(&session, "", &[]);
        assert_eq!(measurement.total_tokens, 0);
        assert!(select_compactable_range(&session, &measurement, 0).is_none());
    }
}
