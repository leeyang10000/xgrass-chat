//! Snapshot a successful compaction as a standalone knowledge-base document.
//!
//! The payload is built while the caller still owns the `Session`, so the
//! shadowed events are read from the log rather than from the derived surface.
//! Archiving itself runs behind [`CompactionArchiver`] and never blocks or
//! fails the compaction.

use std::fmt::Write;

use serde_json::{json, Value};

use crate::llm::{ContentBlock, Message};
use crate::session::Session;

use super::region;
use super::CompactionOutcome;

/// One compaction ready to be indexed by a knowledge-base backend.
#[derive(Clone, Debug, PartialEq)]
pub struct CompactionArchive {
    /// Document name shown in the library listing.
    pub name: String,
    /// Markdown body; its headings become the document's tree.
    pub markdown: String,
    /// Flat metadata: `source`, `session_id`, and `compaction_id`.
    pub metadata: Value,
}

/// Sink for compacted conversations. Implementations must not block: the
/// caller invokes this from the turn that is about to continue.
pub trait CompactionArchiver: Send + Sync {
    /// Persist one archive in the background; failures are logged, not
    /// propagated.
    fn archive(&self, archive: CompactionArchive);
}

struct Round {
    user: String,
    assistant: Vec<String>,
}

/// Build the markdown snapshot for one successful compaction.
///
/// Returns `None` when nothing was folded. Summaries, reasoning, tool calls,
/// tool results, checkpoints, and injected context are deliberately omitted:
/// the document only keeps the plain user/assistant exchange.
pub fn build_archive(session: &Session, outcome: &CompactionOutcome) -> Option<CompactionArchive> {
    if outcome.shadowed_seqs.is_empty() {
        return None;
    }
    let is_model = outcome.strategy != super::LOCAL_STRATEGY;
    let summary_event = session.events().iter().find(|event| {
        (event.kind == "compaction/summary" || (event.kind == "compaction/local" && !is_model))
            && event
                .data
                .get("compactionId")
                .and_then(Value::as_str)
                .is_some_and(|id| id == outcome.compaction_id)
    });
    let time_ms = summary_event
        .map(|event| event.time)
        .unwrap_or_else(crate::session::now_ms);
    let provider = summary_event
        .and_then(|event| event.data.get("provider"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let model = summary_event
        .and_then(|event| event.data.get("model"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let shadowed_tokens = summary_event
        .and_then(|event| event.data.get("shadowedTokenCount"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let time = format_time(time_ms);
    let date = time.get(..10).unwrap_or(time.as_str());
    let title = session_title(session);
    let rounds = collect_rounds(session, &outcome.shadowed_seqs);

    let mut markdown = String::new();
    let _ = writeln!(markdown, "# {title} · {date}");
    markdown.push_str("\n## Metadata\n\n");
    let _ = writeln!(markdown, "- session_id: {}", session.id());
    let _ = writeln!(markdown, "- compaction_id: {}", outcome.compaction_id);
    let _ = writeln!(markdown, "- time: {time}");
    let _ = writeln!(markdown, "- provider: {provider}");
    let _ = writeln!(markdown, "- model: {model}");
    let _ = writeln!(markdown, "- shadowed tokens: {shadowed_tokens}");
    let _ = writeln!(markdown, "- strategy: {}", outcome.strategy);
    if let Some(reason) = summary_event
        .and_then(|event| event.data.get("reason"))
        .and_then(Value::as_str)
    {
        let _ = writeln!(markdown, "- reason: {reason}");
    }
    let _ = writeln!(markdown, "- cwd: {}", session.cwd().unwrap_or_default());
    if is_model {
        markdown.push_str("\n## Summary\n\n");
        markdown.push_str(outcome.summary.trim());
    }
    markdown.push_str("\n\n## Conversation\n");
    if rounds.is_empty() {
        markdown.push_str("\n_No plain conversation turns were kept in this compaction._\n");
    } else {
        for (index, round) in rounds.iter().enumerate() {
            let _ = writeln!(markdown, "\n### Turn {}", index + 1);
            markdown.push_str("\n#### User\n\n");
            markdown.push_str(round.user.trim());
            markdown.push('\n');
            if !round.assistant.is_empty() {
                markdown.push_str("\n#### Assistant\n\n");
                markdown.push_str(&round.assistant.join("\n\n"));
                markdown.push('\n');
            }
        }
    }

    let short: String = outcome.compaction_id.chars().take(8).collect();
    let name = if short.is_empty() {
        format!("compact · {title}")
    } else {
        format!("compact {short} · {title}")
    };
    let metadata = json!({
        "source": "compaction",
        "session_id": session.id(),
        "compaction_id": outcome.compaction_id,
    });
    Some(CompactionArchive {
        name,
        markdown,
        metadata,
    })
}

fn collect_rounds(session: &Session, seqs: &[u64]) -> Vec<Round> {
    let mut rounds: Vec<Round> = Vec::new();
    for seq in seqs {
        let Some(event) = session.events().get(*seq as usize) else {
            continue;
        };
        match event.kind.as_str() {
            "user/message" => {
                let Some(Message::User { source, .. }) = region::event_message(event) else {
                    continue;
                };
                if source.kind != "user" {
                    continue;
                }
                let Some(text) = plain_text(event) else {
                    continue;
                };
                rounds.push(Round {
                    user: text,
                    assistant: Vec::new(),
                });
            }
            "assistant/message" => {
                let Some(Message::Assistant { source, .. }) = region::event_message(event) else {
                    continue;
                };
                // Worker reports and other injected assistant rows are not the
                // conversation's public answers.
                if source.kind != "model" {
                    continue;
                }
                let Some(text) = plain_text(event) else {
                    continue;
                };
                if let Some(round) = rounds.last_mut() {
                    round.assistant.push(text);
                }
            }
            _ => {}
        }
    }
    rounds
}

/// Join only `Text` blocks. A pure tool/reasoning step yields `None`, so it is
/// omitted from the archive instead of leaving an empty heading.
fn plain_text(event: &crate::session::SessionEvent) -> Option<String> {
    let message = region::event_message(event)?;
    let text = message
        .content()
        .iter()
        .filter_map(ContentBlock::as_text)
        .collect::<Vec<_>>()
        .join("\n");
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn session_title(session: &Session) -> String {
    let first_user = session.events().iter().find_map(|event| {
        if event.kind != "user/message" {
            return None;
        }
        let message = region::event_message(event)?;
        let Message::User { ref source, .. } = message else {
            return None;
        };
        (source.kind == "user")
            .then(|| message.text("\n"))
            .filter(|text| !text.trim().is_empty())
    });
    let title = first_user.unwrap_or_else(|| session.id().to_owned());
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let title: String = title.chars().take(40).collect();
    if title.is_empty() {
        session.id().to_owned()
    } else {
        title
    }
}

fn format_time(time_ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(time_ms)
        .map(|time| time.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::MessageSource;
    use crate::session::{SessionHeader, SessionStoreConfig};

    fn temp_session(name: &str) -> Session {
        let root = std::env::temp_dir().join(format!(
            "xgrass-compaction-archive-{name}-{}-{}",
            std::process::id(),
            crate::session::now_ms()
        ));
        let _ = std::fs::remove_dir_all(&root);
        Session::create(
            SessionStoreConfig::new(root.join("sessions")),
            SessionHeader::new("s1", Some("/work".into())),
        )
        .unwrap()
    }

    fn push(session: &mut Session, kind: &str, message: &Message) {
        let value = if kind == "user/message" {
            serde_json::to_value(message).unwrap()
        } else {
            json!({ "message": message })
        };
        session
            .append_surface(kind, value, crate::session::SurfaceOp::Append)
            .unwrap();
    }

    fn outcome(summary: &str) -> CompactionOutcome {
        CompactionOutcome {
            shadowed: 4,
            summary: summary.into(),
            compaction_id: "abcdefgh-1234".into(),
            shadowed_seqs: vec![0, 1, 2, 3, 4, 5],
            strategy: "model-summary".into(),
        }
    }

    fn add_summary(session: &mut Session) {
        session
            .append(
                "compaction/summary",
                json!({
                    "compactionId": "abcdefgh-1234",
                    "summary": "handoff",
                    "shadowedTokenCount": 42,
                    "provider": "p",
                    "model": "m",
                }),
                Default::default(),
            )
            .unwrap();
    }

    #[test]
    fn keeps_only_plain_user_and_assistant_text() {
        let mut session = temp_session("rounds");
        push(&mut session, "system/message", &Message::system("prompt"));
        push(&mut session, "user/message", &Message::user("hello"));
        push(
            &mut session,
            "assistant/message",
            &Message::assistant(
                vec![
                    ContentBlock::reasoning("hidden"),
                    ContentBlock::ToolCall {
                        id: "c1".into(),
                        name: "read".into(),
                        arguments: "{}".into(),
                    },
                ],
                "p",
                "m",
            ),
        );
        push(
            &mut session,
            "assistant/message",
            &Message::assistant(vec![ContentBlock::text("visible answer")], "p", "m"),
        );
        push(
            &mut session,
            "tool/result",
            &Message::tool_result("c1", vec![ContentBlock::text("tool output")], false),
        );
        let checkpoint = Message::injected(
            MessageSource::kind("compact-checkpoint"),
            vec![ContentBlock::text("old summary")],
        );
        push(&mut session, "user/message", &checkpoint);
        push(
            &mut session,
            "user/message",
            &Message::user("next question"),
        );
        add_summary(&mut session);

        let archive = build_archive(&session, &outcome("handoff")).unwrap();
        assert!(archive.markdown.contains("## Metadata"));
        assert!(archive.markdown.contains("## Summary"));
        assert!(archive.markdown.contains("## Conversation"));
        assert!(archive.markdown.contains("### Turn 1"));
        assert!(archive.markdown.contains("hello"));
        assert!(archive.markdown.contains("visible answer"));
        assert!(!archive.markdown.contains("next question"));
        assert!(!archive.markdown.contains("hidden"));
        assert!(!archive.markdown.contains("tool output"));
        assert!(!archive.markdown.contains("old summary"));
        assert!(archive.markdown.contains("- shadowed tokens: 42"));
        assert!(archive.markdown.contains("- provider: p"));
        assert_eq!(archive.metadata["source"], "compaction");
        assert_eq!(archive.metadata["session_id"], "s1");
    }

    #[test]
    fn a_pure_tool_step_does_not_create_an_empty_assistant_section() {
        let mut session = temp_session("tool-step");
        push(&mut session, "user/message", &Message::user("do it"));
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
        add_summary(&mut session);
        let archive = build_archive(&session, &outcome("handoff")).unwrap();
        assert!(archive.markdown.contains("#### User"));
        assert!(!archive.markdown.contains("#### Assistant"));
    }
}
