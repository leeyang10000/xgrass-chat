//! Pick the desktop toast body after a round settles: a lead reply cites the
//! user's question; a worker report cites the task id and agent name.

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
    pending: Option<PendingNotice>,
}

/// One toast payload, formatted with locale only when it is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingNotice {
    Reply(String),
    Task { id: i64, agent: String },
}

impl ActivityTracker {
    pub fn is_idle(&self, generation: u64) -> bool {
        self.generation == generation && !self.main_running && self.workers.is_empty()
    }

    pub fn take_pending(&mut self) -> Option<PendingNotice> {
        self.pending.take()
    }
}

pub fn fallback_notice_body(english: bool) -> &'static str {
    if english {
        "Replied"
    } else {
        "已回复"
    }
}

pub fn notice_body(english: bool, pending: Option<PendingNotice>) -> String {
    match pending {
        Some(PendingNotice::Reply(question)) => reply_notice(english, &question),
        Some(PendingNotice::Task { id, agent }) => task_notice_body(english, id, &agent),
        None => fallback_notice_body(english).to_string(),
    }
}

fn reply_notice(english: bool, question: &str) -> String {
    let question = collapse_notice(question, NOTICE_LIMIT);
    if question.is_empty() {
        return fallback_notice_body(english).to_string();
    }
    if english {
        format!("Replied to {question}")
    } else {
        format!("已回复 {question}")
    }
}

fn task_notice_body(english: bool, id: i64, agent: &str) -> String {
    let head = if english {
        format!("Completed task #{id}")
    } else {
        format!("已完成任务 #{id}")
    };
    let name = collapse_notice(agent, NOTICE_LIMIT);
    if name.is_empty() {
        head
    } else {
        format!("{head} · {name}")
    }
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
            state.pending = Some(PendingNotice::Reply(
                state.last_user_text.clone().unwrap_or_default(),
            ));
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
            if let Some(notice) = task_pending(event) {
                state.pending = Some(notice);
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

fn task_pending(event: &Value) -> Option<PendingNotice> {
    let report = event.get("task_report").unwrap_or(&Value::Null);
    let id = event
        .get("task_id")
        .and_then(Value::as_i64)
        .or_else(|| report.get("taskId").and_then(Value::as_i64))?;
    let agent = report
        .get("subAgentName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    Some(PendingNotice::Task { id, agent })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn apply(state: &mut ActivityTracker, event: Value) -> Option<u64> {
        apply_activity_event(state, &event)
    }

    #[test]
    fn a_finished_reply_cites_the_users_question() {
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
        let pending = state.take_pending();
        assert_eq!(pending, Some(PendingNotice::Reply("写周报".into())));
        assert_eq!(notice_body(false, pending), "已回复 写周报");
        assert_eq!(
            notice_body(true, Some(PendingNotice::Reply("写周报".into()))),
            "Replied to 写周报"
        );
    }

    #[test]
    fn a_task_report_cites_the_id_and_agent_name() {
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
                "agent": { "taskId": 13, "status": "working" }
            }),
        );
        assert!(!state.workers.is_empty());
        apply(
            &mut state,
            json!({
                "type": "subagent-settled",
                "agent": { "taskId": 13, "status": "completed" }
            }),
        );
        let generation = apply(
            &mut state,
            json!({
                "type": "subagent-report",
                "task_id": 13,
                "task_report": {
                    "taskId": 13,
                    "subAgentName": "writer",
                    "shortTitle": "修改贪吃蛇",
                    "title": "贪吃蛇已改好",
                    "task": "in /tmp/snake.html 原地修改"
                }
            }),
        );
        assert!(state.is_idle(generation.unwrap()));
        let pending = state.take_pending();
        assert_eq!(
            pending,
            Some(PendingNotice::Task {
                id: 13,
                agent: "writer".into()
            })
        );
        assert_eq!(notice_body(false, pending), "已完成任务 #13 · writer");
        assert_eq!(
            notice_body(
                true,
                Some(PendingNotice::Task {
                    id: 13,
                    agent: "writer".into()
                })
            ),
            "Completed task #13 · writer"
        );
    }

    #[test]
    fn a_task_report_without_agent_name_keeps_the_id() {
        let mut state = ActivityTracker::default();
        apply(
            &mut state,
            json!({
                "type": "subagent-report",
                "task_id": 4,
                "task_report": { "taskId": 4, "task": "  写夜班安排\n详细列出" }
            }),
        );
        assert_eq!(
            notice_body(false, state.take_pending()),
            "已完成任务 #4"
        );
    }

    #[test]
    fn empty_user_text_falls_back_to_the_stock_copy() {
        assert_eq!(notice_body(false, None), "已回复");
        assert_eq!(notice_body(true, None), "Replied");
        assert_eq!(
            notice_body(false, Some(PendingNotice::Reply("  ".into()))),
            "已回复"
        );
    }

    #[test]
    fn long_user_text_is_truncated() {
        let mut state = ActivityTracker::default();
        let long = "问".repeat(200);
        apply(&mut state, json!({ "type": "user", "text": long }));
        apply(&mut state, json!({ "type": "done" }));
        let PendingNotice::Reply(body) = state.take_pending().unwrap() else {
            panic!("expected a reply notice");
        };
        assert!(body.ends_with('…'));
        assert_eq!(body.chars().count(), NOTICE_LIMIT);
        assert!(notice_body(false, Some(PendingNotice::Reply(body))).starts_with("已回复 "));
    }
}
