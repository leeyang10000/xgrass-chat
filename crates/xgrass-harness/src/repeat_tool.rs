//! Consecutive identical tool-call reminder, matching DeepSeek Harness
//! `packages/guard/repeat-tool-reminder`.
//!
//! Counts only model-direct executions on one `AgentLoop`. Nested calls are
//! out of scope because this crate has no nested execute path. Denied and
//! failed results count; `todo_write` is transparent; a successful
//! `job_output` or `ask_user_question` clears the chain.

use serde_json::Value;

use crate::llm::{ContentBlock, Message, MessageSource};

/// Consecutive counts that inject a reminder (upstream base config).
const THRESHOLDS: [u32; 3] = [3, 5, 8];
/// Upstream default for the detailed-reminder argument preview.
const ARGUMENTS_PREVIEW_CHARS: usize = 500;

const GENTLE_REMINDER: &str =
    "You are repeating the exact same tool call with identical arguments. \
     Carefully analyze the previous result before calling again: if the task is \
     not complete, try a different approach or different arguments instead of \
     repeating the call.";

/// One agent's consecutive-repeat chain.
#[derive(Clone, Debug, Default)]
pub struct RepeatToolGuard {
    chain: Option<Chain>,
}

#[derive(Clone, Debug)]
struct Chain {
    key: String,
    count: u32,
}

impl RepeatToolGuard {
    /// Advance the chain for one model-direct tool result and maybe return a
    /// reminder. `arguments` is the raw JSON string the model produced.
    pub fn observe(&mut self, tool_name: &str, arguments: &str, is_error: bool) -> Option<Message> {
        if !is_error && restarts_chain(tool_name) {
            self.chain = None;
            return None;
        }
        if !tracked(tool_name) {
            return None;
        }
        let canonical = canonicalize_arguments(arguments);
        let key = format!(
            "[{},{}]",
            serde_json::to_string(tool_name).unwrap_or_else(|_| format!("\"{tool_name}\"")),
            serde_json::to_string(&canonical).unwrap_or(canonical.clone())
        );
        let count = match &self.chain {
            Some(chain) if chain.key == key => chain.count + 1,
            _ => 1,
        };
        self.chain = Some(Chain { key, count });
        if !THRESHOLDS.contains(&count) {
            return None;
        }
        let text = if count == THRESHOLDS[0] {
            GENTLE_REMINDER.to_string()
        } else {
            detailed_reminder(tool_name, count, &canonical)
        };
        Some(Message::injected(
            MessageSource::notice("repeat-tool-reminder", format!("{tool_name} × {count}")),
            vec![ContentBlock::text(text)],
        ))
    }

    /// A direct human message ends the chain. Injected system context does not.
    pub fn reset(&mut self) {
        self.chain = None;
    }
}

fn tracked(tool_name: &str) -> bool {
    tool_name != "todo_write"
}

fn restarts_chain(tool_name: &str) -> bool {
    matches!(tool_name, "job_output" | "ask_user_question")
}

/// Deep key-sort of JSON objects; arrays keep order and types.
pub fn canonicalize_arguments(raw: &str) -> String {
    match serde_json::from_str::<Value>(raw) {
        Ok(value) => {
            serde_json::to_string(&sort_json_value(value)).unwrap_or_else(|_| raw.to_string())
        }
        Err(_) => raw.to_string(),
    }
}

fn sort_json_value(value: Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.into_iter().map(sort_json_value).collect()),
        Value::Object(map) => {
            let mut keys: Vec<String> = map.keys().cloned().collect();
            keys.sort();
            let mut sorted = serde_json::Map::new();
            for key in keys {
                if let Some(child) = map.get(&key) {
                    sorted.insert(key, sort_json_value(child.clone()));
                }
            }
            Value::Object(sorted)
        }
        other => other,
    }
}

fn detailed_reminder(tool_name: &str, count: u32, canonical: &str) -> String {
    let mut text = format!(
        "Repeated tool call detected:\n- tool: {tool_name}\n- consecutive_calls: {count}\n"
    );
    if let Some(preview) = arguments_preview(tool_name, canonical) {
        text.push_str(&format!("- arguments: {preview}\n"));
    }
    text.push_str(
        "The repeated calls are not making progress. Do not call this tool with \
         these exact arguments again. Inspect the latest result and choose a \
         different action, different arguments, or finish the task if enough \
         evidence has been gathered.",
    );
    text
}

/// Omit the argument preview when it may contain secrets or a command body.
/// Detection still uses the full canonical string.
fn arguments_preview(tool_name: &str, canonical: &str) -> Option<String> {
    if matches!(
        tool_name,
        "bash" | "pwsh" | "write" | "edit" | "apply_patch"
    ) {
        return None;
    }
    let lower = canonical.to_ascii_lowercase();
    for needle in [
        "password",
        "secret",
        "token",
        "api_key",
        "authorization",
        "credential",
    ] {
        if lower.contains(needle) {
            return None;
        }
    }
    Some(preview_arguments(canonical, ARGUMENTS_PREVIEW_CHARS))
}

fn preview_arguments(canonical: &str, cap: usize) -> String {
    if canonical.len() <= cap {
        return canonical.to_string();
    }
    format!(
        "{}… (+{} more chars)",
        &canonical[..cap],
        canonical.len() - cap
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count_until(guard: &mut RepeatToolGuard, name: &str, args: &str, n: u32) -> Vec<bool> {
        (1..=n)
            .map(|_| guard.observe(name, args, false).is_some())
            .collect()
    }

    #[test]
    fn reminds_only_at_three_five_and_eight() {
        let mut guard = RepeatToolGuard::default();
        let hits = count_until(&mut guard, "read", r#"{"path":"a"}"#, 9);
        assert_eq!(
            hits,
            vec![false, false, true, false, true, false, false, true, false]
        );
    }

    #[test]
    fn object_key_order_is_the_same_call() {
        let mut guard = RepeatToolGuard::default();
        assert!(guard.observe("read", r#"{"b":1,"a":2}"#, false).is_none());
        assert!(guard.observe("read", r#"{"a":2,"b":1}"#, false).is_none());
        assert!(guard.observe("read", r#"{"a":2,"b":1}"#, false).is_some());
    }

    #[test]
    fn array_order_and_types_are_distinct() {
        let mut guard = RepeatToolGuard::default();
        assert!(guard.observe("read", r#"{"x":[1,2]}"#, false).is_none());
        assert!(guard.observe("read", r#"{"x":[2,1]}"#, false).is_none());
        assert_eq!(guard.chain.as_ref().unwrap().count, 1);
        let mut guard = RepeatToolGuard::default();
        guard.observe("read", r#"{"x":1}"#, false);
        guard.observe("read", r#"{"x":"1"}"#, false);
        assert_eq!(guard.chain.as_ref().unwrap().count, 1);
    }

    #[test]
    fn long_shared_prefix_with_different_tails_is_not_the_same_call() {
        let mut guard = RepeatToolGuard::default();
        let a = format!(r#"{{"body":"{}"}}"#, "x".repeat(600));
        let b = format!(r#"{{"body":"{}"}}"#, "x".repeat(599) + "y");
        guard.observe("web_fetch", &a, false);
        guard.observe("web_fetch", &b, false);
        assert_eq!(guard.chain.as_ref().unwrap().count, 1);
    }

    #[test]
    fn todo_write_is_transparent() {
        let mut guard = RepeatToolGuard::default();
        guard.observe("read", r#"{"p":1}"#, false);
        guard.observe("todo_write", r#"{"todos":[]}"#, false);
        guard.observe("read", r#"{"p":1}"#, false);
        assert_eq!(guard.chain.as_ref().unwrap().count, 2);
    }

    #[test]
    fn successful_job_output_clears_the_chain() {
        let mut guard = RepeatToolGuard::default();
        guard.observe("read", r#"{}"#, false);
        guard.observe("read", r#"{}"#, false);
        assert!(guard
            .observe("job_output", r#"{"job_id":"1"}"#, false)
            .is_none());
        assert!(guard.chain.is_none());
        assert!(guard.observe("read", r#"{}"#, false).is_none());
        assert_eq!(guard.chain.as_ref().unwrap().count, 1);
    }

    #[test]
    fn failed_job_output_still_counts() {
        let mut guard = RepeatToolGuard::default();
        assert!(guard
            .observe("job_output", r#"{"job_id":"1"}"#, true)
            .is_none());
        assert_eq!(guard.chain.as_ref().unwrap().count, 1);
        guard.observe("job_output", r#"{"job_id":"1"}"#, true);
        let reminder = guard.observe("job_output", r#"{"job_id":"1"}"#, true);
        assert!(reminder.is_some());
    }

    #[test]
    fn denials_count() {
        let mut guard = RepeatToolGuard::default();
        guard.observe("bash", r#"{"command":"ls"}"#, true);
        guard.observe("bash", r#"{"command":"ls"}"#, true);
        assert!(guard.observe("bash", r#"{"command":"ls"}"#, true).is_some());
    }

    #[test]
    fn a_user_reset_starts_a_new_chain() {
        let mut guard = RepeatToolGuard::default();
        guard.observe("read", r#"{}"#, false);
        guard.observe("read", r#"{}"#, false);
        guard.reset();
        assert!(guard.observe("read", r#"{}"#, false).is_none());
        assert_eq!(guard.chain.as_ref().unwrap().count, 1);
    }

    #[test]
    fn bash_reminder_omits_argument_preview() {
        let mut guard = RepeatToolGuard::default();
        guard.observe("bash", r#"{"command":"secret"}"#, false);
        guard.observe("bash", r#"{"command":"secret"}"#, false);
        let reminder = guard
            .observe("bash", r#"{"command":"secret"}"#, false)
            .unwrap();
        assert!(!reminder.text("").contains("arguments:"));
        assert!(!reminder.text("").contains("secret"));
        guard.observe("bash", r#"{"command":"secret"}"#, false);
        let detailed = guard
            .observe("bash", r#"{"command":"secret"}"#, false)
            .unwrap();
        assert_eq!(detailed.source().kind, "repeat-tool-reminder");
        assert!(!detailed.text("").contains("arguments:"));
    }

    #[test]
    fn canonicalize_sorts_nested_objects() {
        let left = canonicalize_arguments(r#"{"z":{"b":1,"a":2},"y":3}"#);
        let right = canonicalize_arguments(r#"{"y":3,"z":{"a":2,"b":1}}"#);
        assert_eq!(left, right);
    }
}
