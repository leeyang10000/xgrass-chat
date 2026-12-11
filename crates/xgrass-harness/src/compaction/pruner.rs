//! Model-free tool-result pruning.
//!
//! Oversized text results keep their head and tail, with a marker where the
//! middle was removed. The replacement is a normal `SurfaceOp::Replace`, so the
//! JSONL log stays replayable and the surviving head/tail remains useful.

use serde_json::{json, Value};

use crate::llm::ContentBlock;
use crate::session::{AppendOptions, Session, SessionEvent, SurfaceOp};

/// Results longer than this many Unicode code points are pruned.
pub const THRESHOLD_CHARS: usize = 8_192;
/// Code points kept before the marker.
pub const HEAD_CHARS: usize = 4_096;
/// Code points kept after the marker.
pub const TAIL_CHARS: usize = 1_024;
/// Text inserted where the removed middle was.
pub const PRUNE_MARKER: &str = "\n\n[... tool result middle pruned ...]\n\n";

fn text_points(blocks: &[ContentBlock]) -> usize {
    blocks
        .iter()
        .filter_map(ContentBlock::as_text)
        .map(|text| text.chars().count())
        .sum()
}

/// Replace the middle of oversized text with the prune marker. Non-text blocks
/// keep their order. Returns `None` when the result is within budget.
pub fn prune_content(blocks: &[ContentBlock]) -> Option<Vec<ContentBlock>> {
    let total = text_points(blocks);
    if total <= THRESHOLD_CHARS {
        return None;
    }
    let removed_start = HEAD_CHARS;
    let removed_end = total.saturating_sub(TAIL_CHARS);
    let mut consumed = 0usize;
    let mut marker_inserted = false;
    let mut pruned = Vec::with_capacity(blocks.len());
    for block in blocks {
        let ContentBlock::Text { text } = block else {
            pruned.push(block.clone());
            continue;
        };
        let points: Vec<char> = text.chars().collect();
        let block_start = consumed;
        let block_end = block_start + points.len();
        let head_end = points.len().min(removed_start.saturating_sub(block_start));
        let tail_start = points.len().min(removed_end.saturating_sub(block_start));
        let intersects = block_start < removed_end && block_end > removed_start;
        let marker = if intersects && !marker_inserted {
            marker_inserted = true;
            PRUNE_MARKER
        } else {
            ""
        };
        let mut text: String = points[..head_end].iter().collect();
        text.push_str(marker);
        text.extend(points[tail_start..].iter());
        if !text.is_empty() {
            pruned.push(ContentBlock::Text { text });
        }
        consumed = block_end;
    }
    marker_inserted.then_some(pruned)
}

/// Rewrite every oversized current `tool/result` surface node. Each replacement
/// cites the shadowed node and is preceded by a log-only `compaction/prune`
/// marker. Returns the number of rewritten nodes.
pub fn prune_session(session: &mut Session) -> Result<usize, String> {
    let surface: Vec<u64> = session.surface().to_vec();
    let mut candidates: Vec<(u64, SessionEvent)> = Vec::new();
    for seq in surface {
        let Some(event) = session.events().get(seq as usize) else {
            continue;
        };
        if event.kind == "tool/result" {
            candidates.push((seq, event.clone()));
        }
    }

    let mut count = 0usize;
    for (seq, event) in candidates {
        let Some(value) = event.data.get("message") else {
            continue;
        };
        let Ok(crate::llm::Message::Tool { content, .. }) =
            serde_json::from_value::<crate::llm::Message>(value.clone())
        else {
            continue;
        };
        let Some(pruned) = prune_content(&content) else {
            continue;
        };
        let mut message: Value = value.clone();
        message["content"] = serde_json::to_value(&pruned).unwrap_or(Value::Null);
        let chars_before = text_points(&content);
        let chars_after = text_points(&pruned);
        session
            .append(
                "compaction/prune",
                json!({
                    "shadowedRange": { "start": seq, "end": seq },
                    "shadowedSeqs": [seq],
                    "charsBefore": chars_before,
                    "charsAfter": chars_after,
                }),
                AppendOptions::default(),
            )
            .map_err(|error| error.to_string())?;
        let mut data = event.data.clone();
        data["message"] = message;
        session
            .append(
                "tool/result",
                data,
                AppendOptions {
                    surface: Some(SurfaceOp::Replace {
                        start_seq: seq,
                        end_seq: seq,
                    }),
                    source_event_seqs: Some(vec![seq]),
                    ..Default::default()
                },
            )
            .map_err(|error| error.to_string())?;
        count += 1;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_results_are_untouched() {
        let blocks = vec![ContentBlock::text("hello")];
        assert!(prune_content(&blocks).is_none());
    }

    #[test]
    fn a_long_result_keeps_its_head_tail_and_marker() {
        let text = "a".repeat(THRESHOLD_CHARS + 10);
        let blocks = vec![ContentBlock::text(text)];
        let pruned = prune_content(&blocks).unwrap();
        let joined: String = pruned
            .iter()
            .filter_map(ContentBlock::as_text)
            .collect::<Vec<_>>()
            .join("");
        assert!(joined.contains(PRUNE_MARKER));
        assert!(joined.chars().count() < THRESHOLD_CHARS);
        assert!(joined.starts_with("aaaa"));
        assert!(joined.ends_with("aaaa"));
    }

    #[test]
    fn non_text_blocks_keep_their_order() {
        let text = "z".repeat(THRESHOLD_CHARS + 1);
        let blocks = vec![
            ContentBlock::text(text),
            ContentBlock::Reasoning {
                text: "note".into(),
            },
        ];
        let pruned = prune_content(&blocks).unwrap();
        assert!(matches!(
            pruned.last(),
            Some(ContentBlock::Reasoning { .. })
        ));
    }

    #[test]
    fn pruning_replaces_the_surface_node_and_keeps_history() {
        use crate::session::{SessionHeader, SessionStoreConfig};
        let root = std::env::temp_dir().join(format!(
            "xgrass-prune-{}-{}",
            std::process::id(),
            crate::session::now_ms()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let mut session = Session::create(
            SessionStoreConfig::new(root.join("sessions")),
            SessionHeader::new("s1", None),
        )
        .unwrap();
        let text = "x".repeat(THRESHOLD_CHARS + 100);
        let message = crate::llm::Message::tool_result("c1", vec![ContentBlock::text(text)], false);
        session
            .append_surface(
                "tool/result",
                serde_json::json!({ "message": message }),
                SurfaceOp::Append,
            )
            .unwrap();
        assert_eq!(prune_session(&mut session).unwrap(), 1);
        let derived = session.derive_messages();
        assert_eq!(derived.len(), 1);
        assert!(derived[0].text("").chars().count() < THRESHOLD_CHARS);
        assert!(session
            .events()
            .iter()
            .any(|e| e.kind == "compaction/prune"));
    }
}
