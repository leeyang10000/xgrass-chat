//! Pick the desktop toast body after a round settles: the completed turn's
//! user question, or the task title when the settling event is a worker report.

use serde_json::Value;
use std::collections::HashSet;

const NOTICE_LIMIT: usize = 120;

/// What the lead and its workers are doing right now, so a system
/// notification fires only once the whole round has settled.
#[derive(Default)]
pub struct ActivityTracker {
    /// The lead has an open run (`turn-start` seen, `done` not yet).
    pub main_running: bool,
    /// Task ids of workers that are still running.
    pub workers: HashSet<i64>,
    /// Bumped by every activity event; a pending notification is dropped when
    /// the counter moved while it waited.
    pub generation: u64,
    last_user_text: Option<String>,
    pending_body: Option<String>,
}

impl ActivityTracker {
    pub fn is_idle(&self, generation: u64) -> bool {
        self.generation == generation && !self.main_running && self.workers.is_empty()
    }

    pub fn take_pending_body(&mut self) -> Option<String> {
        self.pending_body.take()
    }
}

pub fn fallback_notice_body(english: bool) -> &'static str {
    if english {
        "The reply is ready."
    } else {
        "回复已完成"
    }
}

pub fn notice_body(english: bool, pending: Option<String>) -> String {
    pending
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| fallback_notice_body(english).to_string())
}

/// Apply one chat event. Returns the generation to wait on when this event
/// settled a run, a worker, or a worker report.
pub fn apply_activity_event(state: &mut ActivityTracker, event: &Value) -> Option<u64> {
    let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "user" => {
            remember_user_text(state, event);
            None
        }
        "turn-start" => {
            state.main_running = true;
            bump(state);
            None
        }
        "done" => {
            state.main_running = false;
            state.pending_body = state.last_user_text.clone();
            Some(bump(state))
        }
        "subagent" => {
            apply_subagent(state, event);
            bump(state);
            None
        }
        "subagent-settled" => {
            if let Some(id) = task_id(event) {
                state.workers.remove(&id);
            }
            Some(bump(state))
        }
        "subagent-report" => {
            let title = task_notice_title(event.get("task_report").unwrap_or(&Value::Null));
            if !title.is_empty() {
                state.pending_body = Some(title);
            }
            Some(bump(state))
        }
        _ => None,
    }
}

fn bump(state: &mut ActivityTracker) -> u64 {
    state.generation += 1;
    state.generation
}

fn task_id(event: &Value) -> Option<i64> {
    event
        .get("agent")
        .and_then(|agent| agent.get("taskId"))
        .and_then(Value::as_i64)
}

fn apply_subagent(state: &mut ActivityTracker, event: &Value) {
    let Some(id) = task_id(event) else {
        return;
    };
    let status = event
        .get("agent")
        .and_then(|agent| agent.get("status"))
        .and_then(Value::as_str)
        .unwrap_or("");
    match status {
        "working" => {
            state.workers.insert(id);
        }
        "interrupted" => {
            state.workers.remove(&id);
        }
        _ => {}
    }
}

fn remember_user_text(state: &mut ActivityTracker, event: &Value) {
    let Some(text) = event.get("text").and_then(Value::as_str) else {
        return;
    };
    let line = first_nonempty_line(text);
    if line.is_empty() {
        return;
    }
    state.last_user_text = Some(collapse_notice(&line, NOTICE_LIMIT));
}

fn first_nonempty_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("")
        .to_string()
}

fn collapse_notice(text: &str, limit: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = collapsed.chars().count();
    if count <= limit {
        return collapsed;
    }
    let mut out: String = collapsed.chars().take(limit.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Dispatch short title, else the worker summary heading, else the first
/// line of the full instruction — the same label the completion card uses
/// without the `#id` prefix.
fn task_notice_title(report: &Value) -> String {
    for key in ["shortTitle", "title"] {
        if let Some(value) = report.get(key).and_then(Value::as_str) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return collapse_notice(trimmed, NOTICE_LIMIT);
            }
        }
    }
    let task = report.get("task").and_then(Value::as_str).unwrap_or("");
    collapse_notice(&first_nonempty_line(task), NOTICE_LIMIT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn apply(state: &mut ActivityTracker, event: Value) -> Option<u64> {
        apply_activity_event(state, &event)
    }

    #[test]
    fn a_finished_reply_uses_the_turns_user_question() {
        let mut state = ActivityTracker::default();
        assert!(apply(
            &mut state,
            json!({ "type": "user", "text": "写周报\n附带天气" })
        )
        .is_none());
        apply(&mut state, json!({ "type": "turn-start", "turn": 1 }));
        let generation = apply(&mut state, json!({ "type": "done" }));
        assert_eq!(generation, Some(2));
        assert!(state.is_idle(2));
        assert_eq!(state.take_pending_body().as_deref(), Some("写周报"));
        assert_eq!(notice_body(false, Some("写周报".into())), "写周报");
    }

    #[test]
    fn a_task_report_uses_the_task_title() {
        let mut state = ActivityTracker::default();
        apply(
            &mut state,
            json!({ "type": "user", "text": "帮我改贪吃蛇" }),
        );
        apply(&mut state, json!({ "type": "turn-start", "turn": 1 }));
        apply(&mut state, json!({ "type": "done" }));
        apply(
            &mut state,
            json!({
                "type": "subagent",
                "agent": { "taskId": 2, "status": "working" }
            }),
        );
        assert!(!state.workers.is_empty());
        apply(
            &mut state,
            json!({
                "type": "subagent-settled",
                "agent": { "taskId": 2, "status": "completed" }
            }),
        );
        let generation = apply(
            &mut state,
            json!({
                "type": "subagent-report",
                "task_id": 2,
                "task_report": {
                    "taskId": 2,
                    "shortTitle": "修改贪吃蛇",
                    "title": "贪吃蛇已改好",
                    "task": "in /tmp/snake.html 原地修改"
                }
            }),
        );
        assert!(state.is_idle(generation.unwrap()));
        assert_eq!(state.take_pending_body().as_deref(), Some("修改贪吃蛇"));
    }

    #[test]
    fn a_task_report_falls_back_to_the_instruction_when_untitled() {
        let mut state = ActivityTracker::default();
        apply(
            &mut state,
            json!({
                "type": "subagent-report",
                "task_report": { "task": "  写夜班安排\n详细列出" }
            }),
        );
        assert_eq!(state.take_pending_body().as_deref(), Some("写夜班安排"));
    }

    #[test]
    fn empty_user_text_falls_back_to_the_stock_copy() {
        assert_eq!(notice_body(false, None), "回复已完成");
        assert_eq!(notice_body(true, None), "The reply is ready.");
        assert_eq!(notice_body(false, Some("  ".into())), "回复已完成");
    }

    #[test]
    fn long_user_text_is_truncated() {
        let mut state = ActivityTracker::default();
        let long = "问".repeat(200);
        apply(&mut state, json!({ "type": "user", "text": long }));
        apply(&mut state, json!({ "type": "done" }));
        let body = state.take_pending_body().unwrap();
        assert!(body.ends_with('…'));
        assert_eq!(body.chars().count(), NOTICE_LIMIT);
    }
}
