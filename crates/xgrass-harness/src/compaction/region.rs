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

use super::spec::CompactSpec;

/// Same floor as local forgetting: a model fold that cannot save this many
/// tokens is not worth a summary call.
pub const MIN_PRESSURE_FOLD_TOKENS: u64 = 1_024;

/// One surface node with its heuristic token price.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceNode {
    pub seq: u64,
    pub tokens: u64,
    /// The protected initial `system/message` node.
    pub system: bool,
    /// A `compact-checkpoint` user message from an earlier compaction.
    pub checkpoint: bool,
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
    measure_parts(session.events(), session.surface(), system_prompt, tools)
}

/// Read-only counterpart of [`measure`] over an arbitrary committed log
/// snapshot (no write lease needed).
pub fn measure_parts(
    events: &[SessionEvent],
    surface: &[u64],
    system_prompt: &str,
    tools: &[ToolSchema],
) -> Measurement {
    let system_tokens = estimate_system_prompt(system_prompt);
    let tools_tokens = estimate_tools(tools);
    let mut nodes = Vec::new();
    let mut message_tokens = 0u64;
    for seq in surface {
        let Some(event) = events.get(*seq as usize) else {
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
        let checkpoint = matches!(
            &message,
            Message::User { source, .. } if source.kind == "compact-checkpoint"
        );
        if !system {
            message_tokens += tokens;
        }
        nodes.push(SurfaceNode {
            seq: *seq,
            tokens,
            system,
            checkpoint,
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

/// Count open tool calls before one surface node, in surface order. After a
/// `Replace` event seqs are no longer monotonic, so scan the surface order
/// rather than comparing `seq < cutoff`.
fn open_tool_calls_before_parts(
    events: &[SessionEvent],
    surface: &[u64],
    cutoff: u64,
) -> Option<usize> {
    if !surface.contains(&cutoff) {
        return None;
    }
    let mut open: BTreeSet<String> = BTreeSet::new();
    for &seq in surface {
        if seq == cutoff {
            break;
        }
        let Some(event) = events.get(seq as usize) else {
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
    Some(open.len())
}

/// Whether replacing the surface up to (but excluding) `seq` is safe.
pub fn balanced_before(session: &Session, seq: u64) -> bool {
    balanced_before_parts(session.events(), session.surface(), seq)
}

/// Snapshot-safe balanced boundary check.
pub fn balanced_before_parts(events: &[SessionEvent], surface: &[u64], seq: u64) -> bool {
    open_tool_calls_before_parts(events, surface, seq) == Some(0)
}

/// Snapshot-safe balanced boundary check immediately after `seq` (inclusive).
pub fn balanced_after_parts(events: &[SessionEvent], surface: &[u64], seq: u64) -> bool {
    if !surface.contains(&seq) {
        return false;
    }
    let mut open: BTreeSet<String> = BTreeSet::new();
    for &current in surface {
        let Some(event) = events.get(current as usize) else {
            if current == seq {
                break;
            }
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
        if current == seq {
            break;
        }
    }
    open.is_empty()
}

/// Whether the surface is tool-balanced right after `end_seq`.
pub fn balanced_after(session: &Session, end_seq: u64) -> bool {
    balanced_after_parts(session.events(), session.surface(), end_seq)
}

/// Select the oldest balanced span whose removal still leaves a priced recent
/// tail. Only a leading system head is protected; any later system node is
/// part of the compactable span.
pub fn select_compactable_range(
    session: &Session,
    measurement: &Measurement,
    retain_tokens: u64,
) -> Option<Range> {
    select_range(
        session.events(),
        session.surface(),
        measurement,
        retain_tokens,
        false,
    )
}

/// Snapshot-safe counterpart of [`select_compactable_range`].
pub fn select_compactable_range_parts(
    events: &[SessionEvent],
    surface: &[u64],
    measurement: &Measurement,
    retain_tokens: u64,
) -> Option<Range> {
    select_range(events, surface, measurement, retain_tokens, false)
}

/// Select the span for a manual `/compact`: only the current uncompressed
/// segment counts, i.e. the nodes after the last `compact-checkpoint`. Earlier
/// checkpoints and the history they already folded stay in the surface, so the
/// summarizer never re-merges them into one summary.
pub fn select_manual_range(session: &Session, measurement: &Measurement) -> Option<Range> {
    select_range(session.events(), session.surface(), measurement, 0, true)
}

/// Snapshot-safe counterpart of [`select_manual_range`].
pub fn select_manual_range_parts(
    events: &[SessionEvent],
    surface: &[u64],
    measurement: &Measurement,
) -> Option<Range> {
    select_range(events, surface, measurement, 0, true)
}

/// Whether a model-written pressure fold can actually free space.
///
/// System prompt and tool JSON cannot be compacted, so a static prefix that
/// already sits on the trigger would only chew a tiny message span. A span
/// smaller than [`MIN_PRESSURE_FOLD_TOKENS`], or messages that already fit in
/// the verbatim tail, is not worth a summary call.
pub fn pressure_fold_worthwhile(
    measurement: &Measurement,
    spec: &CompactSpec,
    range: Option<&Range>,
) -> bool {
    let static_prefix = measurement
        .system_tokens
        .saturating_add(measurement.tools_tokens);
    if static_prefix >= spec.threshold_tokens {
        return false;
    }
    if measurement.message_tokens <= spec.retain_tokens {
        return false;
    }
    if let Some(range) = range {
        if range.shadowed_tokens < MIN_PRESSURE_FOLD_TOKENS {
            return false;
        }
    }
    true
}

fn select_range(
    events: &[SessionEvent],
    surface: &[u64],
    measurement: &Measurement,
    retain_tokens: u64,
    since_last_checkpoint: bool,
) -> Option<Range> {
    let nodes = &measurement.nodes;
    if nodes.is_empty() {
        return None;
    }
    // Skip only the leading system head. A system message logged later in the
    // session (common in restored transcripts) is part of the old conversation
    // and is shadowed together with it; keeping it would leave the long history
    // in the request. The leading head is replayed by the summarizer instead.
    let mut first_idx = 0;
    while first_idx < nodes.len() && nodes[first_idx].system {
        first_idx += 1;
    }
    if since_last_checkpoint {
        if let Some(last) = nodes.iter().rposition(|node| node.checkpoint) {
            first_idx = first_idx.max(last + 1);
        }
    }
    if first_idx >= nodes.len() {
        return None;
    }
    // A protected start that is itself unbalanced (a session beginning with a
    // tool result) cannot be compacted safely.
    if !balanced_before_parts(events, surface, nodes[first_idx].seq) {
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
    if keep_from <= first_idx {
        return None;
    }
    while keep_from > first_idx && !balanced_before_parts(events, surface, nodes[keep_from].seq) {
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
    fn a_mid_session_system_is_shadowed_with_the_old_messages() {
        let mut session = temp_session("mid-system");
        push(&mut session, "user/message", &Message::user("first"));
        push(&mut session, "system/message", &Message::system("prompt"));
        push(&mut session, "user/message", &Message::user("long one"));
        push(&mut session, "user/message", &Message::user("long two"));
        push(&mut session, "user/message", &Message::user("tail"));
        let measurement = measure(&session, "", &[]);
        let range = select_compactable_range(&session, &measurement, 0).unwrap();
        // The later system used to become a hard boundary that left the whole
        // conversation in the request. It is now part of the shadowed span.
        assert!(range.shadowed.len() > 1);
        assert!(range.shadowed.contains(&1));
        assert_eq!(range.shadowed, vec![0, 1, 2, 3]);

        let checkpoint = Message::injected(
            crate::llm::MessageSource::kind("compact-checkpoint"),
            vec![ContentBlock::text("summary")],
        );
        session
            .append_surface(
                "user/message",
                serde_json::to_value(&checkpoint).unwrap(),
                SurfaceOp::Replace {
                    start_seq: range.start,
                    end_seq: range.end,
                },
            )
            .unwrap();

        let messages = session.derive_messages();
        assert_eq!(messages.len(), 2);
        assert!(matches!(
            &messages[0],
            Message::User { source, .. } if source.kind == "compact-checkpoint"
        ));
        assert_eq!(messages[1].text(""), "tail");
    }

    #[test]
    fn manual_selection_starts_after_the_last_checkpoint() {
        let mut session = temp_session("manual-checkpoint");
        push(&mut session, "system/message", &Message::system("prompt"));
        push(&mut session, "user/message", &Message::user("old"));
        let checkpoint = Message::injected(
            crate::llm::MessageSource::kind("compact-checkpoint"),
            vec![ContentBlock::text("summary")],
        );
        push(&mut session, "user/message", &checkpoint);
        push(&mut session, "user/message", &Message::user("current one"));
        push(&mut session, "user/message", &Message::user("current two"));
        push(&mut session, "user/message", &Message::user("tail"));
        let measurement = measure(&session, "", &[]);

        // The default (pressure/overflow) selector still folds the old
        // checkpoint into the shadowed span.
        let full = select_compactable_range(&session, &measurement, 0).unwrap();
        assert!(full.shadowed.contains(&2));

        // A manual /compact only rewrites the segment after the checkpoint.
        let manual = select_manual_range(&session, &measurement).unwrap();
        assert_eq!(manual.shadowed, vec![3, 4]);
        assert_eq!(manual.start, 3);
        assert_eq!(manual.end, 4);
    }

    #[test]
    fn manual_selection_with_only_a_tail_after_checkpoint_is_empty() {
        let mut session = temp_session("manual-tail-only");
        push(&mut session, "system/message", &Message::system("prompt"));
        let checkpoint = Message::injected(
            crate::llm::MessageSource::kind("compact-checkpoint"),
            vec![ContentBlock::text("summary")],
        );
        push(&mut session, "user/message", &checkpoint);
        push(&mut session, "user/message", &Message::user("tail"));
        let measurement = measure(&session, "", &[]);
        assert!(select_manual_range(&session, &measurement).is_none());
    }

    #[test]
    fn a_trailing_system_prompt_is_kept_with_the_tail() {
        let mut session = temp_session("tail-system");
        push(&mut session, "user/message", &Message::user("first"));
        push(&mut session, "user/message", &Message::user("second"));
        push(&mut session, "system/message", &Message::system("prompt"));
        let measurement = measure(&session, "prompt", &[]);
        let range = select_compactable_range(&session, &measurement, 0).unwrap();
        // No special protection: the prompt survives only because it is the
        // most recent node and the tail always stays verbatim.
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

    #[test]
    fn balanced_boundaries_scan_surface_order_after_replacements() {
        let mut session = temp_session("nonmonotonic");
        push(&mut session, "system/message", &Message::system("prompt"));
        let first_user = push_seq(&mut session, "user/message", &Message::user("one"));
        let call = push_seq(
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
        let next = push_seq(&mut session, "user/message", &Message::user("next"));
        // Replace the first user node with a new higher seq so surface order is
        // no longer monotonic by seq.
        let replacement = session
            .append_surface(
                "user/message",
                serde_json::to_value(Message::user("replaced")).unwrap(),
                SurfaceOp::Replace {
                    start_seq: first_user,
                    end_seq: first_user,
                },
            )
            .unwrap();
        assert!(replacement > call);
        assert_eq!(session.surface(), &[0, replacement, call, next]);
        // The tool call is still open before `next`, even though `next < call`
        // would have looked closed to a naive `seq < cutoff` scan.
        assert!(!balanced_before(&session, next));
        assert!(balanced_before(&session, call));
    }

    fn push_seq(session: &mut Session, kind: &str, message: &Message) -> u64 {
        let value = if kind == "user/message" {
            serde_json::to_value(message).unwrap()
        } else {
            json!({ "message": message })
        };
        session
            .append_surface(kind, value, SurfaceOp::Append)
            .unwrap()
    }

    fn pressure_spec() -> CompactSpec {
        crate::compaction::resolve_compact_spec(32_000, Some(8_192))
    }

    fn measurement(system: u64, tools: u64, messages: u64) -> Measurement {
        Measurement {
            total_tokens: system + tools + messages,
            system_tokens: system,
            tools_tokens: tools,
            message_tokens: messages,
            nodes: Vec::new(),
        }
    }

    #[test]
    fn pressure_fold_skips_when_static_prefix_already_over_threshold() {
        let spec = pressure_spec();
        let measured = measurement(spec.threshold_tokens, 100, 2_000);
        assert!(!pressure_fold_worthwhile(&measured, &spec, None));
    }

    #[test]
    fn pressure_fold_skips_when_messages_fit_in_the_retain_tail() {
        let spec = pressure_spec();
        let measured = measurement(100, 100, spec.retain_tokens);
        assert!(!pressure_fold_worthwhile(&measured, &spec, None));
    }

    #[test]
    fn pressure_fold_skips_a_span_below_the_saving_floor() {
        let spec = pressure_spec();
        let measured = measurement(1_000, 1_000, spec.retain_tokens + 5_000);
        let range = Range {
            start: 1,
            end: 2,
            shadowed: vec![1],
            shadowed_tokens: MIN_PRESSURE_FOLD_TOKENS - 1,
        };
        assert!(!pressure_fold_worthwhile(&measured, &spec, Some(&range)));
    }

    #[test]
    fn pressure_fold_allows_a_large_message_span() {
        let spec = pressure_spec();
        let measured = measurement(1_000, 1_000, spec.retain_tokens + 8_000);
        let range = Range {
            start: 1,
            end: 4,
            shadowed: vec![1, 2, 3],
            shadowed_tokens: MIN_PRESSURE_FOLD_TOKENS + 500,
        };
        assert!(pressure_fold_worthwhile(&measured, &spec, Some(&range)));
    }
}
