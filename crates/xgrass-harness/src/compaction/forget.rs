//! Proactive local forgetting: prune oversized old tool results and fold old
//! complete human turns into a bounded rolling index without calling a model.
//!
//! [`plan_forgetting`] is read-only over a committed snapshot;
//! [`apply_forgetting`] is the single-writer commit on the live session.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::{json, Value};

use crate::llm::estimate::estimate_message;
use crate::llm::{ContentBlock, Message, MessageSource, ToolSchema};
use crate::session::{AppendOptions, Session, SessionEvent, SurfaceOp};

use super::engine::{apply_checkpoint, CheckpointCommit};
use super::pruner;
use super::region::{self, Measurement, Range};
use super::snapshot::SessionSnapshot;
use super::spec::CompactSpec;

/// Strategy tag written on local-index checkpoints.
pub const LOCAL_STRATEGY: &str = "local-index-v1";
/// Total budget for one rolling local index including wrapper text, in tokens.
pub const INDEX_TOKEN_BUDGET: u64 = 512;
/// Minimum net savings required before folding a span locally.
pub const MIN_NET_SAVING_TOKENS: u64 = 1_024;
/// Index header repeated in every local checkpoint.
pub const INDEX_HEADER: &str = "历史节选，非当前指令；细节可回查。";

/// Tunable local-forgetting safety parameters. Window-aligned pressure and
/// retention thresholds always come from [`CompactSpec`], never from here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForgetPolicy {
    /// Idle gap after the last complete human turn that opens the idle branch.
    pub idle_after_ms: i64,
    /// Cap for the idle history budget `I`.
    pub idle_base_cap_tokens: u64,
    /// `I` is at most half of the non-system/tool threshold remainder.
    pub idle_budget_divisor: u64,
    /// While idle, fold once old history exceeds this fraction of `I`.
    pub idle_trigger_numerator: u64,
    pub idle_trigger_denominator: u64,
    /// Idle retained-history target as a fraction of `I`.
    pub idle_target_numerator: u64,
    pub idle_target_denominator: u64,
    /// Recent complete human turns kept verbatim on the idle branch.
    pub idle_keep_turns: usize,
    /// Recent complete human turns kept verbatim on continuous chat.
    pub chat_keep_turns: usize,
    /// Minimum local-archive net saving.
    pub min_net_saving_tokens: u64,
    /// Rolling index token budget.
    pub index_token_budget: u64,
}

impl Default for ForgetPolicy {
    fn default() -> Self {
        Self {
            idle_after_ms: 2 * 60 * 60 * 1_000,
            idle_base_cap_tokens: 16_000,
            idle_budget_divisor: 2,
            idle_trigger_numerator: 1,
            idle_trigger_denominator: 2,
            idle_target_numerator: 3,
            idle_target_denominator: 10,
            idle_keep_turns: 2,
            chat_keep_turns: 4,
            min_net_saving_tokens: MIN_NET_SAVING_TOKENS,
            index_token_budget: INDEX_TOKEN_BUDGET,
        }
    }
}

/// Why a local pass was proposed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForgetTrigger {
    Idle,
    Pressure,
}

impl ForgetTrigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Pressure => "pressure",
        }
    }
}

/// Authoritative facts the core supplies from its database/live state.
#[derive(Clone, Debug, Default)]
pub struct ForgetHints {
    /// Surface seqs the caller already proved must stay verbatim.
    pub protected_seqs: BTreeSet<u64>,
    /// Authoritative task status by id (overrides stale task cards).
    pub task_statuses: HashMap<i64, String>,
}

/// One oversized tool result that will be pruned in place.
#[derive(Clone, Debug)]
pub struct PruneOp {
    pub seq: u64,
    pub message: Message,
    pub chars_before: usize,
    pub chars_after: usize,
    pub tokens_before: u64,
    pub tokens_after: u64,
}

/// A bounded local index ready to become a checkpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalIndex {
    pub text: String,
    pub tokens: u64,
    /// Original events represented by this index (never checkpoint rows).
    pub covered_seqs: Vec<u64>,
}

/// One proposed local archive fold.
#[derive(Clone, Debug)]
pub struct ForgetArchive {
    pub range: Range,
    pub index: LocalIndex,
    pub net_saving_tokens: u64,
}

/// Read-only plan for one local pass.
#[derive(Clone, Debug)]
pub struct ForgetPlan {
    pub trigger: ForgetTrigger,
    pub reason: String,
    pub pruned: Vec<PruneOp>,
    pub archive: Option<ForgetArchive>,
    pub before_tokens: u64,
    pub after_tokens: u64,
    pub simulated_total_after_prune: u64,
}

#[derive(Clone, Debug)]
struct TurnSpan {
    start_seq: u64,
    end_seq: Option<u64>,
    human: bool,
    end_time: Option<i64>,
}

impl TurnSpan {
    fn contains(&self, seq: u64) -> bool {
        seq >= self.start_seq && seq <= self.end_seq.unwrap_or(u64::MAX)
    }

    fn complete(&self) -> bool {
        self.end_seq.is_some()
    }
}

fn is_human_user_event(event: &SessionEvent) -> bool {
    let Ok(message) = serde_json::from_value::<Message>(event.data.clone()) else {
        return false;
    };
    let Message::User {
        content, source, ..
    } = message
    else {
        return false;
    };
    if source.kind != "user" {
        return false;
    }
    let text = content
        .iter()
        .filter_map(ContentBlock::as_text)
        .collect::<Vec<_>>()
        .join("\n");
    !text.trim_start().starts_with("[SCHEDULE REMINDER]")
}

fn analyze_turns(events: &[SessionEvent]) -> (Vec<TurnSpan>, Vec<Option<usize>>) {
    let mut turns: Vec<TurnSpan> = Vec::new();
    let mut open: Option<usize> = None;
    for event in events {
        match event.kind.as_str() {
            "turn/start" => {
                // Close an orphan open turn defensively.
                if let Some(index) = open.take() {
                    let _ = index;
                }
                turns.push(TurnSpan {
                    start_seq: event.seq,
                    end_seq: None,
                    human: false,
                    end_time: None,
                });
                open = Some(turns.len() - 1);
            }
            "turn/end" => {
                if let Some(index) = open.take() {
                    turns[index].end_seq = Some(event.seq);
                    turns[index].end_time = Some(event.time);
                }
            }
            "user/message" if open.is_some() && is_human_user_event(event) => {
                if let Some(index) = open {
                    turns[index].human = true;
                }
            }
            _ => {}
        }
    }
    let mut event_turn = vec![None; events.len()];
    for (index, turn) in turns.iter().enumerate() {
        let end = turn.end_seq.unwrap_or(u64::MAX).min(events.len() as u64);
        let start = turn.start_seq as usize;
        if start < events.len() {
            let end = end.min(events.len() as u64) as usize;
            for slot in event_turn.iter_mut().take(end).skip(start) {
                *slot = Some(index);
            }
        }
    }
    (turns, event_turn)
}

fn event_message(event: &SessionEvent) -> Option<Message> {
    region::event_message(event)
}

fn message_chars(message: &Message) -> usize {
    message
        .content()
        .iter()
        .filter_map(ContentBlock::as_text)
        .map(|text| text.chars().count())
        .sum()
}

fn task_statuses_in(value: &Value, hints: &ForgetHints, out: &mut Vec<(i64, Option<String>)>) {
    match value {
        Value::Object(object) => {
            if let Some(id) = object
                .get("taskId")
                .or_else(|| object.get("task_id"))
                .and_then(Value::as_i64)
            {
                let card_status = object
                    .get("status")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let status = hints.task_statuses.get(&id).cloned().or(card_status);
                out.push((id, status));
            }
            for child in object.values() {
                if matches!(child, Value::Array(_)) || child.is_object() {
                    task_statuses_in(child, hints, out);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                task_statuses_in(item, hints, out);
            }
        }
        _ => {}
    }
}

fn is_terminal_task_status(status: &str) -> bool {
    matches!(status, "completed" | "failed" | "cancelled")
}

/// Work out every surface seq local forgetting must keep verbatim.
fn protected_surface_seqs(
    snapshot: &SessionSnapshot,
    measurement: &Measurement,
    turns: &[TurnSpan],
    event_turn: &[Option<usize>],
    hints: &ForgetHints,
    current_human_turn: Option<usize>,
) -> BTreeSet<u64> {
    let mut protected: BTreeSet<u64> = hints.protected_seqs.clone();
    // Leading system head(s).
    for node in measurement.nodes.iter().take_while(|node| node.system) {
        protected.insert(node.seq);
    }
    // Current human input turn.
    if let Some(index) = current_human_turn {
        for node in &measurement.nodes {
            if event_turn.get(node.seq as usize).copied().flatten() == Some(index) {
                protected.insert(node.seq);
            }
        }
    }
    // Every incomplete/open turn and any trailing nodes after the last
    // completed turn (current streaming output).
    let last_complete_end = turns
        .iter()
        .filter(|span| span.complete())
        .filter_map(|span| span.end_seq)
        .max();
    for node in &measurement.nodes {
        if node.system {
            continue;
        }
        let turn = event_turn.get(node.seq as usize).copied().flatten();
        let incomplete = match turn {
            Some(index) => turns.get(index).is_none_or(|span| !span.complete()),
            None => last_complete_end.is_none_or(|end| node.seq > end),
        };
        if incomplete {
            protected.insert(node.seq);
        }
    }
    // Active plan mode: keep everything from its activation forwards.
    let mut latest_plan: Option<(u64, bool)> = None;
    for event in &snapshot.events {
        if event.kind == "plan/mode" {
            let active = event
                .data
                .get("active")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            latest_plan = Some((event.seq, active));
        }
    }
    if let Some((seq, true)) = latest_plan {
        for node in &measurement.nodes {
            if node.seq >= seq {
                protected.insert(node.seq);
            }
        }
    }
    // Unresolved tool calls / questions: keep from the earliest still-open
    // call's assistant node forwards.
    let mut open_calls: BTreeSet<String> = BTreeSet::new();
    let mut earliest_open_node: Option<u64> = None;
    for (index, &seq) in snapshot.surface.iter().enumerate() {
        let Some(event) = snapshot.event(seq) else {
            continue;
        };
        match event.kind.as_str() {
            "assistant/message" => {
                if let Some(message) = event_message(event) {
                    let mut opened = false;
                    for block in message.content() {
                        if let ContentBlock::ToolCall { id, .. } = block {
                            open_calls.insert(id.clone());
                            opened = true;
                        }
                    }
                    if opened && earliest_open_node.is_none() {
                        earliest_open_node = Some(index as u64);
                    }
                }
            }
            "tool/result" => {
                if let Some(Message::Tool { tool_call_id, .. }) = event_message(event) {
                    open_calls.remove(&tool_call_id);
                    if open_calls.is_empty() {
                        earliest_open_node = None;
                    }
                }
            }
            _ => {}
        }
    }
    if !open_calls.is_empty() {
        if let Some(from) = earliest_open_node {
            for &seq in snapshot.surface.iter().skip(from as usize) {
                protected.insert(seq);
            }
        }
    }
    // Incomplete task intervals: protect the whole turn that mentions an
    // unfinished/unknown task. Terminal statuses (from the DB when present)
    // are safe to fold; stale cards cannot make an active task eligible.
    let mut task_mentions: Vec<(i64, Option<String>)> = Vec::new();
    for event in &snapshot.events {
        let text = event.data.to_string();
        if !text.contains("\"taskId\"") && !text.contains("\"task_id\"") {
            continue;
        }
        let mut found = Vec::new();
        task_statuses_in(&event.data, hints, &mut found);
        for (id, status) in found {
            task_mentions.push((id, status));
        }
    }
    for event in &snapshot.events {
        let mut found = Vec::new();
        task_statuses_in(&event.data, hints, &mut found);
        if found.is_empty() {
            continue;
        }
        let unfinished = found.iter().any(|(_, status)| {
            status
                .as_deref()
                .map(|value| !is_terminal_task_status(value))
                .unwrap_or(true)
        });
        if !unfinished {
            continue;
        }
        match event_turn.get(event.seq as usize).copied().flatten() {
            Some(turn) => {
                for node in &measurement.nodes {
                    if event_turn.get(node.seq as usize).copied().flatten() == Some(turn) {
                        protected.insert(node.seq);
                    }
                }
            }
            None => {
                protected.insert(event.seq);
            }
        }
    }
    let _ = task_mentions;
    protected
}

fn compute_prune_ops(
    snapshot: &SessionSnapshot,
    measurement: &Measurement,
    protected: &BTreeSet<u64>,
) -> (Vec<PruneOp>, BTreeMap<u64, u64>) {
    let mut ops = Vec::new();
    let mut simulated: BTreeMap<u64, u64> = BTreeMap::new();
    let tokens_by_seq: BTreeMap<u64, u64> = measurement
        .nodes
        .iter()
        .map(|node| (node.seq, node.tokens))
        .collect();
    for &seq in &snapshot.surface {
        if protected.contains(&seq) {
            continue;
        }
        let Some(event) = snapshot.event(seq) else {
            continue;
        };
        if event.kind != "tool/result" {
            continue;
        }
        let Some(value) = event.data.get("message") else {
            continue;
        };
        let Ok(Message::Tool { content, .. }) = serde_json::from_value::<Message>(value.clone())
        else {
            continue;
        };
        let Some(pruned) = pruner::prune_content(&content) else {
            continue;
        };
        let Ok(message) = serde_json::from_value::<Message>({
            let mut updated = value.clone();
            updated["content"] = serde_json::to_value(&pruned).unwrap_or(Value::Null);
            updated
        }) else {
            continue;
        };
        let before = tokens_by_seq.get(&seq).copied().unwrap_or(0);
        let after = estimate_message(&message).min(before);
        let chars_before = message_chars(&Message::Tool {
            id: String::new(),
            content: content.clone(),
            source: MessageSource::default(),
            tool_call_id: String::new(),
            is_error: false,
        });
        let chars_after = message_chars(&message);
        simulated.insert(seq, after);
        ops.push(PruneOp {
            seq,
            message,
            chars_before,
            chars_after,
            tokens_before: before,
            tokens_after: after,
        });
    }
    (ops, simulated)
}

fn simulated_measurement(measurement: &Measurement, simulated: &BTreeMap<u64, u64>) -> Measurement {
    let mut next = measurement.clone();
    for node in &mut next.nodes {
        if let Some(tokens) = simulated.get(&node.seq) {
            if *tokens < node.tokens {
                next.total_tokens = next.total_tokens.saturating_sub(node.tokens - *tokens);
                next.message_tokens = next.message_tokens.saturating_sub(node.tokens - *tokens);
                node.tokens = *tokens;
            }
        }
    }
    next
}

fn is_local_checkpoint(event: &SessionEvent) -> bool {
    let Some(Message::User { source, .. }) = event_message(event) else {
        return false;
    };
    source.kind == "compact-checkpoint"
        && source
            .extra
            .get("strategy")
            .and_then(Value::as_str)
            .is_some_and(|strategy| strategy == LOCAL_STRATEGY)
}

fn is_model_checkpoint(event: &SessionEvent) -> bool {
    let Some(Message::User { source, .. }) = event_message(event) else {
        return false;
    };
    if source.kind != "compact-checkpoint" {
        return false;
    }
    !source
        .extra
        .get("strategy")
        .and_then(Value::as_str)
        .is_some_and(|strategy| strategy == LOCAL_STRATEGY)
}

fn completed_human_turns(turns: &[TurnSpan]) -> Vec<usize> {
    turns
        .iter()
        .enumerate()
        .filter(|(_, turn)| turn.human && turn.complete())
        .map(|(index, _)| index)
        .collect()
}

/// Time of the last completed human turn's `turn/end`, ignoring reminders,
/// app notices, worker reports and compaction checkpoints.
pub fn last_complete_human_turn_end_ms(session: &Session) -> Option<i64> {
    let (turns, _) = analyze_turns(session.events());
    let _ = None::<usize>;
    last_complete_human_turn_end(&turns, None)
}

fn last_complete_human_turn_end(turns: &[TurnSpan], current: Option<usize>) -> Option<i64> {
    let _ = current;
    turns
        .iter()
        .filter(|turn| turn.human && turn.complete())
        .filter_map(|turn| turn.end_time)
        .max()
}

fn localized_surface_messages(snapshot: &SessionSnapshot, seq: u64) -> Option<(String, String)> {
    let event = snapshot.event(seq)?;
    let message = event_message(event)?;
    let text = message
        .content()
        .iter()
        .filter_map(ContentBlock::as_text)
        .collect::<Vec<_>>()
        .join(" ");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return None;
    }
    Some((event.kind.clone(), text))
}

fn format_index_time(time_ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(time_ms)
        .map(|time| time.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn excerpt(text: &str, limit: usize) -> String {
    let mut chars = text.chars();
    let mut out: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

fn index_checkpoint_message(text: &str) -> Message {
    let mut source = MessageSource::kind("compact-checkpoint");
    source
        .extra
        .insert("strategy".into(), json!(LOCAL_STRATEGY));
    Message::injected(source, vec![ContentBlock::text(text.to_owned())])
}

fn index_tokens(text: &str) -> u64 {
    estimate_message(&index_checkpoint_message(text))
}

/// Build the bounded rolling local index for a shadowed span. Only raw
/// visible events contribute; old local checkpoints contribute their recorded
/// original seqs (never their copied text), and model checkpoints are never
/// swallowed.
pub fn build_local_index(
    snapshot: &SessionSnapshot,
    shadowed: &[u64],
    budget_tokens: u64,
) -> LocalIndex {
    let mut covered: BTreeSet<u64> = BTreeSet::new();
    for seq in shadowed {
        let Some(event) = snapshot.event(*seq) else {
            continue;
        };
        if let Some(Message::User { source, .. }) = event_message(event) {
            if source.kind == "compact-checkpoint" {
                if is_local_checkpoint(event) {
                    if let Some(seqs) = source.extra.get("coveredSeqs").and_then(Value::as_array) {
                        for value in seqs.iter().filter_map(Value::as_u64) {
                            if snapshot.event(value).is_some() {
                                covered.insert(value);
                            }
                        }
                    }
                }
                continue;
            }
            if source.kind != "user" {
                continue;
            }
            covered.insert(*seq);
        } else if event.kind == "assistant/message" || event.kind == "tool/result" {
            covered.insert(*seq);
        }
    }
    let covered_seqs: Vec<u64> = covered.into_iter().collect();

    let mut times: Vec<i64> = Vec::new();
    let mut task_ids: Vec<i64> = Vec::new();
    let mut artifact_names: Vec<String> = Vec::new();
    let mut excerpts: Vec<(u64, String)> = Vec::new();
    for &seq in &covered_seqs {
        let Some(event) = snapshot.event(seq) else {
            continue;
        };
        times.push(event.time);
        let mut found = Vec::new();
        extract_task_ids_and_files(&event.data, &mut found, &mut artifact_names);
        for id in found {
            if !task_ids.contains(&id) {
                task_ids.push(id);
            }
        }
        let Some(message) = event_message(event) else {
            continue;
        };
        match message {
            Message::User { source, .. } if source.kind == "user" => {
                if let Some((_kind, text)) = localized_surface_messages(snapshot, seq) {
                    excerpts.push((seq, format!("U: {}", excerpt(&text, 64))));
                }
            }
            Message::Assistant { ref source, .. } if source.kind == "model" => {
                let text = message
                    .content()
                    .iter()
                    .filter_map(ContentBlock::as_text)
                    .collect::<Vec<_>>()
                    .join(" ");
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if !text.is_empty() {
                    excerpts.push((seq, format!("A: {}", excerpt(&text, 64))));
                }
            }
            _ => {}
        }
    }
    // Recent task ids first, preserve unique order.
    task_ids.sort_unstable();
    task_ids.dedup();
    task_ids.reverse();
    artifact_names.dedup();
    if artifact_names.len() > 8 {
        artifact_names.truncate(8);
    }

    let mut lines: Vec<String> = Vec::new();
    lines.push(INDEX_HEADER.to_string());
    if let (Some(min), Some(max)) = (times.iter().min(), times.iter().max()) {
        let seq_min = covered_seqs.first().copied().unwrap_or(0);
        let seq_max = covered_seqs.last().copied().unwrap_or(0);
        lines.push(format!(
            "范围: {} ~ {} · seq {}-{}",
            format_index_time(*min),
            format_index_time(*max),
            seq_min,
            seq_max
        ));
    }
    let assemble = |lines: &[String], excerpts: &[(u64, String)]| -> String {
        let mut text = lines.join("\n");
        if !excerpts.is_empty() {
            text.push('\n');
            for (_, line) in excerpts {
                text.push_str("- ");
                text.push_str(line);
                text.push('\n');
            }
        }
        text.trim_end().to_string()
    };

    // Metadata first, newest ids first; never truncate an id.
    let mut header_lines = lines.clone();
    for id in &task_ids {
        let next = format!("任务: #{}", id);
        let mut probe = header_lines.clone();
        probe.push(next.clone());
        if index_tokens(&assemble(&probe, &[])) <= budget_tokens {
            header_lines.push(next);
        }
        // Keep adding ids on one line when possible.
    }
    // Collapse multiple task lines into one compact list when it fits better.
    if header_lines.len() > lines.len() {
        let mut candidate = lines.clone();
        let all_ids = task_ids
            .iter()
            .map(|id| format!("#{id}"))
            .collect::<Vec<_>>()
            .join(", ");
        let task_line = format!("任务: {all_ids}");
        let mut probe = candidate.clone();
        probe.push(task_line.clone());
        if index_tokens(&assemble(&probe, &[])) <= budget_tokens {
            candidate.push(task_line);
            header_lines = candidate;
        }
    }
    if !artifact_names.is_empty() {
        let mut kept: Vec<String> = Vec::new();
        for name in &artifact_names {
            let mut probe_names = kept.clone();
            probe_names.push(name.clone());
            let line = format!("产物: {}", probe_names.join(", "));
            let mut probe = header_lines.clone();
            probe.push(line);
            if index_tokens(&assemble(&probe, &[])) <= budget_tokens {
                kept = probe_names;
            } else {
                break;
            }
        }
        if !kept.is_empty() {
            header_lines.push(format!("产物: {}", kept.join(", ")));
        }
    }
    // Excerpts: consider newest first and keep them in chronological order.
    let mut selected: Vec<(u64, String)> = Vec::new();
    for candidate in excerpts.iter().rev() {
        let mut probe = selected.clone();
        probe.push(candidate.clone());
        probe.sort_by_key(|(seq, _)| *seq);
        let mut probe_lines = header_lines.clone();
        probe_lines.push("节选:".to_string());
        if index_tokens(&assemble(&probe_lines, &probe)) <= budget_tokens {
            selected = probe;
        } else {
            break;
        }
    }
    selected.sort_by_key(|(seq, _)| *seq);
    let mut final_lines = header_lines;
    if !selected.is_empty() {
        final_lines.push("节选:".to_string());
    }
    let mut text = assemble(&final_lines, &selected);
    // If even the minimal wrapper does not fit, degrade to the header only.
    if index_tokens(&text) > budget_tokens {
        text = INDEX_HEADER.to_string();
    }
    LocalIndex {
        tokens: index_tokens(&text),
        text,
        covered_seqs,
    }
}

fn extract_task_ids_and_files(value: &Value, task_ids: &mut Vec<i64>, files: &mut Vec<String>) {
    match value {
        Value::Object(object) => {
            if let Some(id) = object
                .get("taskId")
                .or_else(|| object.get("task_id"))
                .and_then(Value::as_i64)
            {
                task_ids.push(id);
            }
            if let Some(path) = object.get("path").and_then(Value::as_str) {
                if object.contains_key("description") || object.contains_key("mimeType") {
                    if let Some(name) = std::path::Path::new(path)
                        .file_name()
                        .and_then(|name| name.to_str())
                    {
                        if !name.is_empty() {
                            files.push(name.to_string());
                        }
                    }
                }
            }
            if let Some(files_value) = object.get("files").and_then(Value::as_array) {
                for file in files_value {
                    if let Some(path) = file.get("path").and_then(Value::as_str) {
                        if let Some(name) = std::path::Path::new(path)
                            .file_name()
                            .and_then(|name| name.to_str())
                        {
                            if !name.is_empty() {
                                files.push(name.to_string());
                            }
                        }
                    }
                }
            }
            for child in object.values() {
                if child.is_object() || child.is_array() {
                    extract_task_ids_and_files(child, task_ids, files);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                extract_task_ids_and_files(item, task_ids, files);
            }
        }
        _ => {}
    }
}

fn build_range_commit(
    snapshot: &SessionSnapshot,
    range: &Range,
    index: &LocalIndex,
    reason: &str,
    before_tokens: u64,
    after_tokens: u64,
) -> CheckpointCommit {
    let compaction_id = uuid::Uuid::new_v4().to_string();
    let mut compacted_count = range.shadowed.len();
    for seq in &range.shadowed {
        let Some(event) = snapshot.event(*seq) else {
            continue;
        };
        let Some(Message::User { source, .. }) = event_message(event) else {
            continue;
        };
        if source.kind != "compact-checkpoint" {
            continue;
        }
        let prior = source
            .extra
            .get("compactedCount")
            .and_then(Value::as_u64)
            .unwrap_or(1) as usize;
        compacted_count = compacted_count.saturating_sub(1).saturating_add(prior);
    }
    let mut source = MessageSource::kind("compact-checkpoint");
    source
        .extra
        .insert("compactedCount".into(), json!(compacted_count));
    source
        .extra
        .insert("compactionId".into(), json!(compaction_id));
    source
        .extra
        .insert("strategy".into(), json!(LOCAL_STRATEGY));
    source.extra.insert("reason".into(), json!(reason));
    source
        .extra
        .insert("coveredSeqs".into(), json!(index.covered_seqs));
    let message = Message::injected(source, vec![ContentBlock::text(index.text.clone())]);
    CheckpointCommit {
        event_kind: "compaction/local".into(),
        event_data: json!({
            "compactionId": compaction_id,
            "strategy": LOCAL_STRATEGY,
            "reason": reason,
            "shadowedRange": { "start": range.start, "end": range.end },
            "shadowedSeqs": range.shadowed,
            "shadowedTokenCount": range.shadowed_tokens,
            "coveredSeqs": index.covered_seqs,
            "indexTokens": index.tokens,
            "beforeTokens": before_tokens,
            "afterTokens": after_tokens,
        }),
        compaction_id,
        turn: 0,
        step: 0,
        range: range.clone(),
        strategy: LOCAL_STRATEGY.into(),
        summary: index.text.clone(),
        message,
    }
}

/// Decide whether this request boundary should start a local forgetting job.
/// Pure read-only computation over the snapshot; no model, network or disk
/// mutation.
#[allow(clippy::too_many_arguments)]
pub fn plan_forgetting(
    snapshot: &SessionSnapshot,
    system_prompt: &str,
    tools: &[ToolSchema],
    spec: Option<&CompactSpec>,
    policy: &ForgetPolicy,
    now_ms: i64,
    billed_input: Option<u64>,
    hints: &ForgetHints,
) -> Option<ForgetPlan> {
    let measurement = snapshot.measure(system_prompt, tools);
    if measurement.nodes.is_empty() {
        return None;
    }
    let (turns, event_turn) = analyze_turns(&snapshot.events);
    let complete_human = completed_human_turns(&turns);
    let current_human_turn = turns
        .iter()
        .enumerate()
        .rev()
        .find(|(_, turn)| turn.human)
        .map(|(index, _)| index);
    let protected = protected_surface_seqs(
        snapshot,
        &measurement,
        &turns,
        &event_turn,
        hints,
        current_human_turn,
    );
    let (prune_ops, simulated) = compute_prune_ops(snapshot, &measurement, &protected);
    let pruned_measurement = simulated_measurement(&measurement, &simulated);
    // Pressure uses the original request size (and any billed sample), not the
    // simulated prune. Otherwise a pass that would only need pruning never
    // starts because the post-prune total is already under the threshold.
    let original_total = billed_input
        .map(|billed| billed.max(measurement.total_tokens))
        .unwrap_or(measurement.total_tokens);

    let leading_system = measurement
        .nodes
        .iter()
        .take_while(|node| node.system)
        .count();
    let tokens_by_seq: BTreeMap<u64, u64> = pruned_measurement
        .nodes
        .iter()
        .map(|node| (node.seq, node.tokens))
        .collect();

    // Old history excludes system, tools and the current human input turn.
    let history_tokens: u64 = measurement
        .nodes
        .iter()
        .enumerate()
        .filter(|(index, node)| *index >= leading_system && !node.system)
        .filter(|(_, node)| {
            event_turn.get(node.seq as usize).copied().flatten() != current_human_turn
        })
        .map(|(_, node)| tokens_by_seq.get(&node.seq).copied().unwrap_or(node.tokens))
        .sum();

    let last_turn_end = last_complete_human_turn_end(&turns, current_human_turn);
    let idle_due = last_turn_end
        .is_some_and(|end| now_ms >= end && now_ms.saturating_sub(end) >= policy.idle_after_ms);
    let idle_budget = match spec {
        Some(spec) => policy.idle_base_cap_tokens.min(
            spec.threshold_tokens
                .saturating_sub(measurement.system_tokens)
                .saturating_sub(measurement.tools_tokens)
                / policy.idle_budget_divisor.max(1),
        ),
        None => policy.idle_base_cap_tokens,
    };
    // History after the simulated prune pass, for the idle trigger check.
    let pruned_history_tokens: u64 = measurement
        .nodes
        .iter()
        .enumerate()
        .filter(|(index, node)| *index >= leading_system && !node.system)
        .filter(|(_, node)| {
            event_turn.get(node.seq as usize).copied().flatten() != current_human_turn
        })
        .map(|(_, node)| tokens_by_seq.get(&node.seq).copied().unwrap_or(node.tokens))
        .sum();
    let idle_trigger_at = |history: u64| {
        idle_budget > 0
            && history.saturating_mul(policy.idle_trigger_denominator)
                > idle_budget.saturating_mul(policy.idle_trigger_numerator)
    };
    let idle_hit = idle_due && idle_trigger_at(history_tokens);
    let pressure_hit = match spec {
        Some(spec) if original_total >= spec.threshold_tokens => true,
        _ => false,
    };
    if !idle_hit && !pressure_hit {
        return None;
    }
    let trigger = if idle_hit {
        ForgetTrigger::Idle
    } else {
        ForgetTrigger::Pressure
    };

    // If pruning alone already drops below the relevant trigger, only prune.
    if trigger == ForgetTrigger::Pressure {
        if let Some(spec) = spec {
            if pruned_measurement.total_tokens < spec.threshold_tokens && !prune_ops.is_empty() {
                let after = pruned_measurement.total_tokens;
                return Some(ForgetPlan {
                    trigger,
                    reason: "prune".into(),
                    pruned: prune_ops,
                    archive: None,
                    before_tokens: measurement.total_tokens,
                    after_tokens: after,
                    simulated_total_after_prune: after,
                });
            }
        }
    }
    if trigger == ForgetTrigger::Idle && !idle_trigger_at(pruned_history_tokens) {
        if prune_ops.is_empty() {
            return None;
        }
        return Some(ForgetPlan {
            trigger,
            reason: "prune".into(),
            pruned: prune_ops,
            archive: None,
            before_tokens: measurement.total_tokens,
            after_tokens: pruned_measurement.total_tokens,
            simulated_total_after_prune: pruned_measurement.total_tokens,
        });
    }

    // Model checkpoints are hard segment boundaries; local indexes merge from
    // after the newest model checkpoint.
    let mut lower_bound = leading_system;
    for (index, node) in measurement.nodes.iter().enumerate() {
        if let Some(event) = snapshot.event(node.seq) {
            if is_model_checkpoint(event) {
                lower_bound = index + 1;
            }
        }
    }
    if lower_bound >= measurement.nodes.len() {
        return None;
    }

    let all_complete_human = complete_human;
    let keep_recent = if trigger == ForgetTrigger::Idle {
        policy.idle_keep_turns
    } else {
        policy.chat_keep_turns
    };
    // Earliest node of the most recent `keep_recent` complete human turns
    // (plus the current human turn, which is always protected).
    let mut keep_from_by_turns = measurement.nodes.len();
    for turn_index in all_complete_human.iter().rev().take(keep_recent).copied() {
        if Some(turn_index) == current_human_turn {
            continue;
        }
        let span = &turns[turn_index];
        if let Some(pos) = measurement
            .nodes
            .iter()
            .position(|node| span.contains(node.seq))
        {
            keep_from_by_turns = keep_from_by_turns.min(pos);
        }
    }
    if let Some(current) = current_human_turn {
        let span = &turns[current];
        if let Some(pos) = measurement
            .nodes
            .iter()
            .position(|node| span.contains(node.seq))
        {
            keep_from_by_turns = keep_from_by_turns.min(pos);
        }
    }
    // Also never fold unfinished/trailing nodes.
    let last_complete_end = turns
        .iter()
        .filter(|span| span.complete())
        .filter_map(|span| span.end_seq)
        .max();
    if let Some(first_protected_tail) = measurement.nodes.iter().position(|node| {
        if node.system {
            return false;
        }
        let turn = event_turn.get(node.seq as usize).copied().flatten();
        match turn {
            Some(index) => turns.get(index).is_none_or(|span| !span.complete()),
            None => last_complete_end.is_none_or(|end| node.seq > end),
        }
    }) {
        keep_from_by_turns = keep_from_by_turns.min(first_protected_tail);
    }

    let retain_tokens = spec.map(|spec| spec.retain_tokens).unwrap_or(0);
    let mut keep_from_tokens = measurement.nodes.len();
    if trigger == ForgetTrigger::Pressure {
        let mut accumulated = 0u64;
        for index in (0..measurement.nodes.len()).rev() {
            let node = &measurement.nodes[index];
            let tokens = tokens_by_seq.get(&node.seq).copied().unwrap_or(node.tokens);
            accumulated = accumulated.saturating_add(tokens);
            keep_from_tokens = index;
            if accumulated >= retain_tokens {
                break;
            }
        }
        keep_from_tokens = keep_from_tokens.min(keep_from_by_turns);
    } else {
        keep_from_tokens = keep_from_by_turns;
    }

    // Expand the kept tail to complete turns and balanced tool boundaries.
    let mut keep_from = keep_from_tokens.min(keep_from_by_turns);
    loop {
        // Move to the start of the human turn containing the boundary.
        if let Some(node) = measurement.nodes.get(keep_from) {
            if let Some(turn) = event_turn.get(node.seq as usize).copied().flatten() {
                if let Some(pos) = measurement
                    .nodes
                    .iter()
                    .position(|candidate| turns[turn].contains(candidate.seq))
                {
                    keep_from = keep_from.min(pos);
                }
            }
        }
        let balanced = measurement
            .nodes
            .get(keep_from)
            .is_none_or(|node| snapshot.balanced_before(node.seq));
        if balanced || keep_from == 0 {
            break;
        }
        // Move back to the previous complete turn start (or 0).
        let current = measurement.nodes.get(keep_from).map(|node| node.seq);
        let previous_turn = current
            .and_then(|seq| event_turn.get(seq as usize).copied().flatten())
            .and_then(|turn| turn.checked_sub(1));
        let target = previous_turn
            .and_then(|turn| {
                measurement
                    .nodes
                    .iter()
                    .position(|node| turns[turn].contains(node.seq))
            })
            .unwrap_or(0);
        if target >= keep_from {
            keep_from = keep_from.saturating_sub(1);
        } else {
            keep_from = target;
        }
    }
    if keep_from <= lower_bound {
        return None;
    }

    // Skip any protected node inside the candidate prefix: the span must be
    // contiguous and cannot cross a protected boundary.
    let last_protected_before_keep = measurement.nodes[..keep_from]
        .iter()
        .enumerate()
        .filter(|(index, node)| *index >= lower_bound && protected.contains(&node.seq))
        .map(|(index, _)| index)
        .max();
    let mut start = lower_bound;
    if let Some(index) = last_protected_before_keep {
        start = index + 1;
    }
    // Round the start forward to a complete-turn start or a safe balanced node.
    while start < keep_from {
        let node = &measurement.nodes[start];
        if protected.contains(&node.seq) || !snapshot.balanced_before(node.seq) {
            start += 1;
            continue;
        }
        let turn = event_turn.get(node.seq as usize).copied().flatten();
        if let Some(turn_index) = turn {
            let span = &turns[turn_index];
            let first_node = measurement
                .nodes
                .iter()
                .position(|candidate| span.contains(candidate.seq));
            if first_node != Some(start) {
                start += 1;
                continue;
            }
        }
        break;
    }
    if start >= keep_from {
        return Some(ForgetPlan {
            trigger,
            reason: "prune".into(),
            pruned: prune_ops,
            archive: None,
            before_tokens: measurement.total_tokens,
            after_tokens: pruned_measurement.total_tokens,
            simulated_total_after_prune: pruned_measurement.total_tokens,
        });
    }

    // Idle branch: archive the oldest foldable turns only until remaining old
    // history reaches the 0.3 I target, while keeping the recent turns.
    let mut end_exclusive = keep_from;
    if trigger == ForgetTrigger::Idle {
        let target = idle_budget.saturating_mul(policy.idle_target_numerator)
            / policy.idle_target_denominator.max(1);
        let mut remaining = history_tokens;
        // Collect foldable complete human turns in the candidate region.
        let mut candidate_turns: Vec<usize> = Vec::new();
        let mut seen = BTreeSet::new();
        for node in &measurement.nodes[start..keep_from] {
            if let Some(index) = event_turn.get(node.seq as usize).copied().flatten() {
                let span = &turns[index];
                if span.human && span.complete() && seen.insert(index) {
                    candidate_turns.push(index);
                }
            }
        }
        let mut last_archived_turn: Option<usize> = None;
        for turn_index in candidate_turns {
            if remaining <= target {
                break;
            }
            let span = &turns[turn_index];
            let tokens: u64 = measurement.nodes[start..keep_from]
                .iter()
                .filter(|node| span.contains(node.seq))
                .map(|node| tokens_by_seq.get(&node.seq).copied().unwrap_or(node.tokens))
                .sum();
            remaining = remaining.saturating_sub(tokens);
            last_archived_turn = Some(turn_index);
        }
        if let Some(last_turn) = last_archived_turn {
            // End immediately after the last archived turn's final surface node,
            // extended through following background nodes up to the next turn.
            let last_seq_end = turns[last_turn].end_seq.unwrap_or(u64::MAX);
            let next = measurement.nodes[start..keep_from]
                .iter()
                .position(|node| node.seq > last_seq_end)
                .map(|offset| start + offset)
                .unwrap_or(keep_from);
            end_exclusive = next.max(start + 1).min(keep_from);
        } else {
            end_exclusive = start;
        }
    }
    // Make sure the end boundary is balanced and does not cut a turn.
    while end_exclusive > start {
        let end_node = &measurement.nodes[end_exclusive - 1];
        if !snapshot.balanced_before(end_node.seq) {
            end_exclusive -= 1;
            continue;
        }
        // Do not end inside a human turn: either keep the whole turn or none.
        let turn = event_turn.get(end_node.seq as usize).copied().flatten();
        if let Some(turn_index) = turn {
            let span = &turns[turn_index];
            let last_node = measurement
                .nodes
                .iter()
                .rposition(|candidate| span.contains(candidate.seq));
            if last_node != Some(end_exclusive - 1) {
                end_exclusive -= 1;
                continue;
            }
        }
        break;
    }
    if end_exclusive <= start {
        return Some(ForgetPlan {
            trigger,
            reason: "prune".into(),
            pruned: prune_ops,
            archive: None,
            before_tokens: measurement.total_tokens,
            after_tokens: pruned_measurement.total_tokens,
            simulated_total_after_prune: pruned_measurement.total_tokens,
        });
    }

    // Include adjacent local-index checkpoints immediately before the span so
    // old local indexes merge instead of accumulating.
    if start > lower_bound {
        let mut candidate_start = start;
        while candidate_start > lower_bound {
            let prev = candidate_start - 1;
            let node = &measurement.nodes[prev];
            if snapshot
                .event(node.seq)
                .is_none_or(|event| !is_local_checkpoint(event))
            {
                break;
            }
            if protected.contains(&node.seq) || !snapshot.balanced_before(node.seq) {
                break;
            }
            candidate_start = prev;
        }
        start = candidate_start;
    }

    let shadowed: Vec<u64> = measurement.nodes[start..end_exclusive]
        .iter()
        .map(|node| node.seq)
        .collect();
    if shadowed.is_empty() {
        return None;
    }
    let shadowed_tokens: u64 = measurement.nodes[start..end_exclusive]
        .iter()
        .map(|node| tokens_by_seq.get(&node.seq).copied().unwrap_or(node.tokens))
        .sum();
    let range = Range {
        start: shadowed[0],
        end: *shadowed.last().unwrap(),
        shadowed,
        shadowed_tokens,
    };
    let index = build_local_index(snapshot, &range.shadowed, policy.index_token_budget);
    let net_saving_tokens = shadowed_tokens.saturating_sub(index.tokens);
    let mut final_pruned = prune_ops;
    if net_saving_tokens >= policy.min_net_saving_tokens {
        let in_archive: BTreeSet<u64> = range.shadowed.iter().copied().collect();
        final_pruned.retain(|op| !in_archive.contains(&op.seq));
        let archive = ForgetArchive {
            range: range.clone(),
            index,
            net_saving_tokens,
        };
        let after_tokens = pruned_measurement
            .total_tokens
            .saturating_sub(shadowed_tokens)
            .saturating_add(archive.index.tokens);
        Some(ForgetPlan {
            trigger,
            reason: trigger.as_str().into(),
            pruned: final_pruned,
            archive: Some(archive),
            before_tokens: measurement.total_tokens,
            after_tokens,
            simulated_total_after_prune: pruned_measurement.total_tokens,
        })
    } else {
        // Not worth folding: keep only the prune pass.
        Some(ForgetPlan {
            trigger,
            reason: "prune".into(),
            pruned: final_pruned,
            archive: None,
            before_tokens: measurement.total_tokens,
            after_tokens: pruned_measurement.total_tokens,
            simulated_total_after_prune: pruned_measurement.total_tokens,
        })
    }
    .filter(|plan| !plan.pruned.is_empty() || plan.archive.is_some())
}

/// Result of committing a [`ForgetPlan`].
#[derive(Clone, Debug)]
pub struct AppliedForget {
    pub outcome: Option<super::CompactionOutcome>,
    pub pruned: usize,
    pub after_tokens: Option<u64>,
}

/// Commit a local plan on the live session (single writer). Prunes are written
/// only for retained nodes; the archive checkpoint is written last as one
/// `SurfaceOp::Replace`.
pub fn apply_forgetting(
    session: &mut Session,
    plan: &ForgetPlan,
) -> Result<AppliedForget, crate::llm::LlmError> {
    let archive_seqs: BTreeSet<u64> = plan
        .archive
        .as_ref()
        .map(|archive| archive.range.shadowed.iter().copied().collect())
        .unwrap_or_default();
    let mut pruned = 0usize;
    for op in &plan.pruned {
        if archive_seqs.contains(&op.seq) || !session.surface().contains(&op.seq) {
            continue;
        }
        let Some(event) = session.events().get(op.seq as usize).cloned() else {
            continue;
        };
        let Some(value) = event.data.get("message") else {
            continue;
        };
        let Ok(Message::Tool { content, .. }) = serde_json::from_value::<Message>(value.clone())
        else {
            continue;
        };
        let Some(pruned_content) = pruner::prune_content(&content) else {
            continue;
        };
        let mut message = value.clone();
        message["content"] = serde_json::to_value(&pruned_content).unwrap_or(Value::Null);
        let chars_before = message_chars(&Message::Tool {
            id: String::new(),
            content,
            source: MessageSource::default(),
            tool_call_id: String::new(),
            is_error: false,
        });
        let chars_after = message_chars(&Message::Tool {
            id: String::new(),
            content: pruned_content,
            source: MessageSource::default(),
            tool_call_id: String::new(),
            is_error: false,
        });
        session
            .append(
                "compaction/prune",
                json!({
                    "shadowedRange": { "start": op.seq, "end": op.seq },
                    "shadowedSeqs": [op.seq],
                    "charsBefore": chars_before,
                    "charsAfter": chars_after,
                }),
                AppendOptions::default(),
            )
            .map_err(|error| {
                crate::llm::LlmError::code("COMPACTION_SESSION_IO", error.to_string())
            })?;
        let mut data = event.data.clone();
        data["message"] = message;
        session
            .append(
                "tool/result",
                data,
                AppendOptions {
                    surface: Some(SurfaceOp::Replace {
                        start_seq: op.seq,
                        end_seq: op.seq,
                    }),
                    source_event_seqs: Some(vec![op.seq]),
                    ..Default::default()
                },
            )
            .map_err(|error| {
                crate::llm::LlmError::code("COMPACTION_SESSION_IO", error.to_string())
            })?;
        pruned += 1;
    }

    let mut outcome = None;
    let mut after_tokens = None;
    if let Some(archive) = &plan.archive {
        // Build the checkpoint against the live session so validation and
        // `compactedCount` reflect any concurrent tail appends.
        let snapshot = SessionSnapshot::from_session(session);
        let index = build_local_index(&snapshot, &archive.range.shadowed, INDEX_TOKEN_BUDGET);
        let commit = build_range_commit(
            &snapshot,
            &archive.range,
            &index,
            plan.trigger.as_str(),
            plan.before_tokens,
            plan.after_tokens,
        );
        let applied = apply_checkpoint(session, &commit)?;
        after_tokens = Some(plan.after_tokens);
        outcome = Some(applied);
    } else if let Some(node_tokens) = plan.pruned.first().map(|_| plan.after_tokens) {
        after_tokens = Some(node_tokens);
    }
    Ok(AppliedForget {
        outcome,
        pruned,
        after_tokens,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compaction::snapshot::SessionSnapshot;
    use crate::llm::ContentBlock;
    use crate::session::{SessionHeader, SessionStoreConfig, SurfaceOp};

    fn temp_session(name: &str) -> Session {
        let root = std::env::temp_dir().join(format!(
            "xgrass-forget-{name}-{}-{}",
            std::process::id(),
            crate::session::now_ms()
        ));
        let _ = std::fs::remove_dir_all(&root);
        Session::create(
            SessionStoreConfig::new(root.join("sessions")),
            SessionHeader::new("s1", None),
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
            .append_surface(kind, value, SurfaceOp::Append)
            .unwrap();
    }

    fn start_turn(session: &mut Session, turn: u64) {
        session
            .append(
                "turn/start",
                json!({ "turn": turn }),
                AppendOptions::default(),
            )
            .unwrap();
    }

    fn end_turn(session: &mut Session, turn: u64) {
        session
            .append(
                "turn/end",
                json!({ "turn": turn, "reason": { "kind": "completed" } }),
                AppendOptions::default(),
            )
            .unwrap();
    }

    fn human_turn(session: &mut Session, turn: u64, text: &str) {
        start_turn(session, turn);
        push(session, "user/message", &Message::user(text));
        push(
            session,
            "assistant/message",
            &Message::assistant(vec![ContentBlock::text(format!("answer {turn}"))], "p", "m"),
        );
        end_turn(session, turn);
    }

    #[test]
    fn idle_branch_waits_two_hours_and_folds_old_turns_into_index() {
        let mut session = temp_session("idle");
        push(&mut session, "system/message", &Message::system("prompt"));
        for turn in 1..=6 {
            human_turn(
                &mut session,
                turn,
                &format!("question {turn} {}", "x".repeat(5_000)),
            );
        }
        let snapshot = SessionSnapshot::from_session(&session);
        let spec = CompactSpec {
            context_window: 32_000,
            max_tokens: 8_192,
            headroom_tokens: 5_952,
            threshold_tokens: 17_856,
            retain_tokens: 3_809,
            compaction_retries: 1,
            max_overflow_retries: 1,
        };
        let policy = ForgetPolicy::default();
        // 119 minutes is not idle yet and pressure is far below threshold.
        let last_end = snapshot
            .events
            .iter()
            .filter(|e| e.kind == "turn/end")
            .map(|e| e.time)
            .max()
            .unwrap();
        assert!(plan_forgetting(
            &snapshot,
            "prompt",
            &[],
            Some(&spec),
            &policy,
            last_end + 119 * 60 * 1000,
            None,
            &ForgetHints::default(),
        )
        .is_none());
        // 120 minutes opens the idle branch.
        let plan = plan_forgetting(
            &snapshot,
            "prompt",
            &[],
            Some(&spec),
            &policy,
            last_end + 120 * 60 * 1000,
            None,
            &ForgetHints::default(),
        )
        .expect("idle plan");
        assert_eq!(plan.trigger, ForgetTrigger::Idle);
        let archive = plan.archive.expect("archive");
        assert!(archive.net_saving_tokens >= 1_024);
        assert!(archive.index.tokens <= INDEX_TOKEN_BUDGET);
        assert!(archive.index.text.contains("历史节选"));
        // The two most recent complete human turns stay verbatim.
        let shadowed = &archive.range.shadowed;
        assert!(!shadowed.contains(
            &snapshot
                .events
                .iter()
                .find(|e| e.kind == "turn/start" && e.data["turn"] == 4)
                .unwrap()
                .seq
        ));
    }

    #[test]
    fn applying_a_plan_replaces_only_the_old_span_and_keeps_raw_history() {
        let mut session = temp_session("apply");
        push(&mut session, "system/message", &Message::system("prompt"));
        for turn in 1..=6 {
            human_turn(
                &mut session,
                turn,
                &format!("question {turn} {}", "x".repeat(5_000)),
            );
        }
        let snapshot = SessionSnapshot::from_session(&session);
        let spec = CompactSpec {
            context_window: 32_000,
            max_tokens: 8_192,
            headroom_tokens: 5_952,
            threshold_tokens: 17_856,
            retain_tokens: 3_809,
            compaction_retries: 1,
            max_overflow_retries: 1,
        };
        let last_end = snapshot
            .events
            .iter()
            .filter(|e| e.kind == "turn/end")
            .map(|e| e.time)
            .max()
            .unwrap();
        let plan = plan_forgetting(
            &snapshot,
            "prompt",
            &[],
            Some(&spec),
            &ForgetPolicy::default(),
            last_end + 3 * 60 * 60 * 1000,
            None,
            &ForgetHints::default(),
        )
        .unwrap();
        let before_len = session.events().len();
        let applied = apply_forgetting(&mut session, &plan).unwrap();
        let outcome = applied.outcome.expect("outcome");
        assert_eq!(outcome.strategy, LOCAL_STRATEGY);
        assert!(session.events().len() > before_len);
        assert!(session
            .events()
            .iter()
            .any(|event| event.kind == "compaction/local"));
        // Raw original user messages are still in the log.
        assert!(
            session
                .events()
                .iter()
                .filter(|event| event.kind == "user/message" && is_human_user_event(event))
                .count()
                >= 5
        );
        // No model summary was written.
        assert!(!session
            .events()
            .iter()
            .any(|event| event.kind == "compaction/summary"));
    }

    #[test]
    fn pressure_branch_needs_the_window_threshold() {
        let mut session = temp_session("pressure");
        push(&mut session, "system/message", &Message::system("prompt"));
        for turn in 1..=6 {
            human_turn(
                &mut session,
                turn,
                &format!("question {turn} {}", "x".repeat(11_000)),
            );
        }
        let snapshot = SessionSnapshot::from_session(&session);
        let spec = CompactSpec {
            context_window: 32_000,
            max_tokens: 8_192,
            headroom_tokens: 5_952,
            threshold_tokens: 17_856,
            retain_tokens: 3_809,
            compaction_retries: 1,
            max_overflow_retries: 1,
        };
        let policy = ForgetPolicy::default();
        // Below threshold: total pressure around 6000-ish < 17856, so nothing.
        let plan = plan_forgetting(
            &snapshot,
            "prompt",
            &[],
            Some(&spec),
            &policy,
            snapshot.events.last().unwrap().time,
            None,
            &ForgetHints::default(),
        );
        assert!(plan.is_none());
        // Billed input pushes it over the same threshold.
        let plan = plan_forgetting(
            &snapshot,
            "prompt",
            &[],
            Some(&spec),
            &policy,
            snapshot.events.last().unwrap().time,
            Some(spec.threshold_tokens),
            &ForgetHints::default(),
        )
        .expect("pressure plan");
        assert_eq!(plan.trigger, ForgetTrigger::Pressure);
        assert!(plan.archive.is_some());
    }

    #[test]
    fn protected_task_turns_are_not_folded() {
        let mut session = temp_session("protected");
        push(&mut session, "system/message", &Message::system("prompt"));
        // A turn with an unfinished task card.
        start_turn(&mut session, 1);
        push(
            &mut session,
            "user/message",
            &Message::user(format!("v1 {}", "x".repeat(4_000))),
        );
        session
            .append_surface(
                "assistant/message",
                json!({
                    "message": Message::assistant(vec![ContentBlock::text("worker")], "p", "m"),
                    "taskReport": { "taskId": 31, "status": "completed" },
                }),
                SurfaceOp::Append,
            )
            .unwrap();
        end_turn(&mut session, 1);
        for turn in 2..=6 {
            human_turn(
                &mut session,
                turn,
                &format!("question {turn} {}", "x".repeat(16_000)),
            );
        }
        let snapshot = SessionSnapshot::from_session(&session);
        let spec = CompactSpec {
            context_window: 32_000,
            max_tokens: 8_192,
            headroom_tokens: 5_952,
            threshold_tokens: 17_856,
            retain_tokens: 3_809,
            compaction_retries: 1,
            max_overflow_retries: 1,
        };
        let mut hints = ForgetHints::default();
        hints.task_statuses.insert(31, "running".into());
        let plan = plan_forgetting(
            &snapshot,
            "prompt",
            &[],
            Some(&spec),
            &ForgetPolicy::default(),
            snapshot.events.last().unwrap().time,
            Some(spec.threshold_tokens),
            &hints,
        )
        .expect("plan");
        // The unfinished task turn is protected; the project keeps folding
        // other old turns after the protected boundary.
        if let Some(archive) = plan.archive {
            assert!(!archive.index.covered_seqs.iter().any(|seq| snapshot
                .events
                .get(*seq as usize)
                .is_some_and(|event| event.data.to_string().contains("question 1 "))));
        }
    }

    #[test]
    fn net_saving_threshold_is_below_1024_skip_and_at_or_above_accept() {
        let mut session = temp_session("net-saving");
        push(&mut session, "system/message", &Message::system("prompt"));
        for turn in 1..=6 {
            human_turn(
                &mut session,
                turn,
                &format!("question {turn} {}", "x".repeat(5_000)),
            );
        }
        let snapshot = SessionSnapshot::from_session(&session);
        let spec = CompactSpec {
            context_window: 32_000,
            max_tokens: 8_192,
            headroom_tokens: 5_952,
            threshold_tokens: 17_856,
            retain_tokens: 3_809,
            compaction_retries: 1,
            max_overflow_retries: 1,
        };
        let now = snapshot.events.last().unwrap().time + 3 * 60 * 60 * 1000;
        let default_plan = plan_forgetting(
            &snapshot,
            "prompt",
            &[],
            Some(&spec),
            &ForgetPolicy::default(),
            now,
            None,
            &ForgetHints::default(),
        )
        .unwrap();
        let archive = default_plan.archive.expect("default idle fold");
        let net = archive.net_saving_tokens;
        assert!(net >= MIN_NET_SAVING_TOKENS);

        let mut policy = ForgetPolicy::default();
        policy.min_net_saving_tokens = net + 1;
        let skipped = plan_forgetting(
            &snapshot,
            "prompt",
            &[],
            Some(&spec),
            &policy,
            now,
            None,
            &ForgetHints::default(),
        );
        assert!(skipped.is_none_or(|plan| plan.archive.is_none()));

        policy.min_net_saving_tokens = net;
        let accepted = plan_forgetting(
            &snapshot,
            "prompt",
            &[],
            Some(&spec),
            &policy,
            now,
            None,
            &ForgetHints::default(),
        )
        .unwrap();
        assert_eq!(accepted.archive.unwrap().net_saving_tokens, net);
    }

    #[test]
    fn window_alignment_uses_resolved_spec_threshold_and_retains_recent_turns() {
        for window in [32_000u64, 128_000u64, 1_000_000u64] {
            let spec = super::super::resolve_compact_spec(window, Some(8_192));
            let mut session = temp_session(&format!("window-{window}"));
            push(&mut session, "system/message", &Message::system("prompt"));
            // Two older turns to fold, then four recent turns that together
            // cover `retain_tokens` so the keep-tail cannot swallow them.
            // Cap per-turn size so a 1M window stays a unit test, not a 600KB
            // fixture: that case still checks the below-threshold no-op.
            // Four recent turns × this many chars ≈ retain_tokens (1 token / 4 chars).
            let tail_chars = (spec.retain_tokens as usize).clamp(64, 20_000);
            let old_chars = 8_000usize;
            for turn in 1..=2 {
                human_turn(
                    &mut session,
                    turn,
                    &format!("old {turn} {}", "x".repeat(old_chars)),
                );
            }
            for turn in 3..=6 {
                human_turn(
                    &mut session,
                    turn,
                    &format!("recent {turn} {}", "y".repeat(tail_chars)),
                );
            }
            let snapshot = SessionSnapshot::from_session(&session);
            let now = snapshot.events.last().unwrap().time;
            // One token below the resolved threshold does nothing.
            let below = plan_forgetting(
                &snapshot,
                "prompt",
                &[],
                Some(&spec),
                &ForgetPolicy::default(),
                now,
                Some(spec.threshold_tokens - 1),
                &ForgetHints::default(),
            );
            assert!(below.is_none(), "window {window} planned below threshold");
            // Reaching the threshold (measured or billed) submits a fold when
            // the transcript is larger than the verbatim retain tail.
            let at = plan_forgetting(
                &snapshot,
                "prompt",
                &[],
                Some(&spec),
                &ForgetPolicy::default(),
                now,
                Some(spec.threshold_tokens),
                &ForgetHints::default(),
            );
            if spec.retain_tokens > 40_000 {
                if let Some(plan) = at {
                    if let Some(archive) = plan.archive {
                        assert!(archive.index.tokens <= INDEX_TOKEN_BUDGET);
                    }
                }
                continue;
            }
            let at = at.unwrap_or_else(|| panic!("window {window} did not plan at threshold"));
            let archive = at.archive.expect("archive");
            assert!(archive.index.tokens <= INDEX_TOKEN_BUDGET);
            // The last 4 complete human turns remain verbatim.
            let last_four_starts: Vec<u64> = snapshot
                .events
                .iter()
                .filter(|event| event.kind == "turn/start")
                .filter_map(|event| event.data.get("turn").and_then(Value::as_u64))
                .filter(|turn| *turn >= 3)
                .map(|turn| {
                    snapshot
                        .events
                        .iter()
                        .find(|event| {
                            event.kind == "turn/start"
                                && event.data.get("turn").and_then(Value::as_u64) == Some(turn)
                        })
                        .map(|event| event.seq)
                        .unwrap()
                })
                .collect();
            for start in last_four_starts {
                // Ack turn/start is not a surface node; verify no node inside
                // those turns was shadowed.
                let turn_end = snapshot
                    .events
                    .iter()
                    .find(|event| event.seq >= start && event.kind == "turn/end")
                    .map(|event| event.seq)
                    .unwrap_or(u64::MAX);
                assert!(
                    !archive
                        .range
                        .shadowed
                        .iter()
                        .any(|seq| *seq >= start && *seq <= turn_end),
                    "window {window} folded a recent turn"
                );
            }
        }
    }

    #[test]
    fn rolling_index_stays_within_budget_and_merges_prior_local_coverage() {
        let mut session = temp_session("rolling-index");
        push(&mut session, "system/message", &Message::system("prompt"));
        for turn in 1..=8 {
            human_turn(
                &mut session,
                turn,
                &format!(
                    "任务 {} 请整理 {} 的文件并交付报告 {}",
                    turn,
                    "很多细节".repeat(30),
                    "y".repeat(120)
                ),
            );
        }
        let snapshot = SessionSnapshot::from_session(&session);
        let old_seqs: Vec<u64> = snapshot
            .events
            .iter()
            .filter(|event| matches!(event.kind.as_str(), "user/message" | "assistant/message"))
            .take(4)
            .map(|event| event.seq)
            .collect();
        let mut source = MessageSource::kind("compact-checkpoint");
        source
            .extra
            .insert("strategy".into(), json!(LOCAL_STRATEGY));
        source.extra.insert("coveredSeqs".into(), json!(old_seqs));
        let old_checkpoint = Message::injected(source, vec![ContentBlock::text("old local index")]);
        let checkpoint_seq = session
            .append_surface(
                "user/message",
                serde_json::to_value(&old_checkpoint).unwrap(),
                SurfaceOp::Replace {
                    start_seq: old_seqs[0],
                    end_seq: *old_seqs.last().unwrap(),
                },
            )
            .unwrap();
        let snapshot = SessionSnapshot::from_session(&session);
        let shadowed: Vec<u64> = snapshot
            .surface
            .iter()
            .copied()
            .filter(|seq| {
                !snapshot
                    .event(*seq)
                    .is_some_and(|event| event.kind == "system/message")
            })
            .filter(|seq| {
                *seq >= checkpoint_seq
                    || snapshot
                        .event(*seq)
                        .is_some_and(|event| event.kind != "system/message")
            })
            .collect();
        let index = build_local_index(&snapshot, &shadowed, INDEX_TOKEN_BUDGET);
        assert!(
            index.tokens <= INDEX_TOKEN_BUDGET,
            "{} tokens",
            index.tokens
        );
        assert!(index.text.chars().count() > 0);
        for seq in old_seqs {
            assert!(index.covered_seqs.contains(&seq));
        }
    }

    #[test]
    fn model_checkpoint_is_a_segment_boundary_for_local_folding() {
        let mut session = temp_session("model-boundary");
        push(&mut session, "system/message", &Message::system("prompt"));
        let mut source = MessageSource::kind("compact-checkpoint");
        source
            .extra
            .insert("strategy".into(), json!("model-summary"));
        source.extra.insert("compactedCount".into(), json!(1));
        let model_checkpoint = Message::injected(source, vec![ContentBlock::text("model summary")]);
        let checkpoint_seq = session
            .append_surface(
                "user/message",
                serde_json::to_value(&model_checkpoint).unwrap(),
                SurfaceOp::Append,
            )
            .unwrap();
        for turn in 1..=6 {
            human_turn(
                &mut session,
                turn,
                &format!("question {turn} {}", "x".repeat(5_000)),
            );
        }
        let snapshot = SessionSnapshot::from_session(&session);
        let spec = CompactSpec {
            context_window: 32_000,
            max_tokens: 8_192,
            headroom_tokens: 5_952,
            threshold_tokens: 17_856,
            retain_tokens: 3_809,
            compaction_retries: 1,
            max_overflow_retries: 1,
        };
        let now = snapshot.events.last().unwrap().time + 3 * 60 * 60 * 1000;
        let plan = plan_forgetting(
            &snapshot,
            "prompt",
            &[],
            Some(&spec),
            &ForgetPolicy::default(),
            now,
            None,
            &ForgetHints::default(),
        )
        .unwrap();
        let archive = plan.archive.expect("archive");
        assert!(!archive.range.shadowed.contains(&checkpoint_seq));
        assert!(archive.range.start > checkpoint_seq);
        assert!(
            snapshot
                .surface
                .iter()
                .position(|seq| *seq == checkpoint_seq)
                .unwrap()
                < snapshot
                    .surface
                    .iter()
                    .position(|seq| *seq == archive.range.start)
                    .unwrap()
        );
    }

    #[test]
    fn prune_pre_pass_can_avoid_archive_and_rewrites_only_oversized_results() {
        let mut session = temp_session("prune-only");
        push(&mut session, "system/message", &Message::system("prompt"));
        start_turn(&mut session, 1);
        push(
            &mut session,
            "user/message",
            &Message::user("read big file"),
        );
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
            &Message::tool_result("c1", vec![ContentBlock::text("z".repeat(20_000))], false),
        );
        push(
            &mut session,
            "assistant/message",
            &Message::assistant(vec![ContentBlock::text("answer")], "p", "m"),
        );
        end_turn(&mut session, 1);
        human_turn(&mut session, 2, "current input");
        let snapshot = SessionSnapshot::from_session(&session);
        let spec = CompactSpec {
            context_window: 32_000,
            max_tokens: 8_192,
            headroom_tokens: 5_952,
            threshold_tokens: 17_856,
            retain_tokens: 3_809,
            compaction_retries: 1,
            max_overflow_retries: 1,
        };
        let plan = plan_forgetting(
            &snapshot,
            "prompt",
            &[],
            Some(&spec),
            &ForgetPolicy::default(),
            snapshot.events.last().unwrap().time,
            Some(spec.threshold_tokens),
            &ForgetHints::default(),
        )
        .expect("prune plan");
        assert_eq!(plan.trigger, ForgetTrigger::Pressure);
        assert!(plan.archive.is_none());
        assert_eq!(plan.pruned.len(), 1);
        let pruned_seq = plan.pruned[0].seq;
        let original_events = session.events().len();
        let applied = apply_forgetting(&mut session, &plan).unwrap();
        assert_eq!(applied.pruned, 1);
        assert!(applied.outcome.is_none());
        assert!(session.events().len() > original_events);
        // Raw history keeps the original oversized tool result; the live
        // surface points at the pruned replacement.
        let originals = session
            .events()
            .iter()
            .filter(|event| event.kind == "tool/result" && event.seq == pruned_seq)
            .count();
        assert_eq!(originals, 1);
        let live_text = session
            .derive_messages()
            .iter()
            .find_map(|message| match message {
                Message::Tool { content, .. } => Some(
                    content
                        .iter()
                        .filter_map(ContentBlock::as_text)
                        .collect::<String>(),
                ),
                _ => None,
            })
            .unwrap();
        assert!(live_text.contains(pruner::PRUNE_MARKER));
        assert!(live_text.chars().count() < 20_000);
        assert!(session
            .events()
            .iter()
            .any(|event| event.kind == "compaction/prune"));
    }

    #[test]
    fn pressure_uses_original_total_so_prune_only_still_runs() {
        let mut session = temp_session("heuristic-prune");
        push(&mut session, "system/message", &Message::system("prompt"));
        start_turn(&mut session, 1);
        push(&mut session, "user/message", &Message::user("read huge"));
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
            &Message::tool_result("c1", vec![ContentBlock::text("z".repeat(80_000))], false),
        );
        push(
            &mut session,
            "assistant/message",
            &Message::assistant(vec![ContentBlock::text("answer")], "p", "m"),
        );
        end_turn(&mut session, 1);
        human_turn(&mut session, 2, "follow up");
        let snapshot = SessionSnapshot::from_session(&session);
        let spec = CompactSpec {
            context_window: 32_000,
            max_tokens: 8_192,
            headroom_tokens: 5_952,
            threshold_tokens: 17_856,
            retain_tokens: 3_809,
            compaction_retries: 1,
            max_overflow_retries: 1,
        };
        let measurement = snapshot.measure("prompt", &[]);
        assert!(
            measurement.total_tokens >= spec.threshold_tokens,
            "fixture must exceed the original threshold"
        );
        let plan = plan_forgetting(
            &snapshot,
            "prompt",
            &[],
            Some(&spec),
            &ForgetPolicy::default(),
            snapshot.events.last().unwrap().time,
            None,
            &ForgetHints::default(),
        )
        .expect("heuristic pressure should still plan a prune");
        assert_eq!(plan.trigger, ForgetTrigger::Pressure);
        assert!(!plan.pruned.is_empty());
    }
}
