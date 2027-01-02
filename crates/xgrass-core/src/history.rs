//! Convert the JSONL session surface into the settled transcript the UI
//! renders. Live increments still travel as `ChatEvent`.

use serde::Serialize;
use serde_json::{json, Value};

use std::collections::{BTreeMap, HashMap};

use crate::events::UserAttachment as AttachmentRef;
use crate::schedule::ScheduleRecord;
use xgrass_app::AppMessageRecord;
use xgrass_harness::llm::{ContentBlock, Message, MessageSource};

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

/// Replay the usage stamped on a worker-report parent row. The record keeps
/// the child's aggregated snake_case buckets plus the wall duration.
fn task_usage_view(value: &Value) -> Option<UsageView> {
    if !value.is_object() {
        return None;
    }
    let number = |key: &str| value.get(key).and_then(Value::as_u64);
    let input_tokens = number("input_tokens")?;
    let output_tokens = number("output_tokens").unwrap_or(0);
    let cache_read_tokens = number("cache_read_tokens");
    let cache_write_tokens = number("cache_write_tokens");
    let total_tokens = number("total_tokens").unwrap_or(
        input_tokens
            + output_tokens
            + cache_read_tokens.unwrap_or(0)
            + cache_write_tokens.unwrap_or(0),
    );
    Some(UsageView {
        input_tokens,
        cache_read_tokens: cache_read_tokens.filter(|value| *value > 0),
        cache_write_tokens: cache_write_tokens.filter(|value| *value > 0),
        total_tokens,
        output_tokens,
        provider: value
            .get("provider")
            .and_then(Value::as_str)
            .map(str::to_string),
        model: value
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_string),
        first_token_ms: number("first_token_ms"),
        decode_ms: number("decode_ms"),
        duration_ms: number("duration_ms"),
    })
}

fn collect_timings(
    events: &[xgrass_harness::session::SessionEvent],
) -> BTreeMap<(u64, u64), Value> {
    let mut timings = BTreeMap::new();
    for event in events {
        if event.kind != "xgrass/timing" {
            continue;
        }
        let Some(turn) = event.data.get("turn").and_then(Value::as_u64) else {
            continue;
        };
        let Some(step) = event.data.get("step").and_then(Value::as_u64) else {
            continue;
        };
        timings.insert((turn, step), event.data.clone());
    }
    timings
}

fn assistant_route(data: &Value) -> (Option<String>, Option<String>) {
    let Some(value) = data.get("message") else {
        return (None, None);
    };
    let Ok(message) = serde_json::from_value::<Message>(value.clone()) else {
        return (None, None);
    };
    match message {
        Message::Assistant { source, .. } => (source.provider, source.model),
        _ => (None, None),
    }
}

fn overlay_timing(usage: &mut UsageView, data: &Value, timings: &BTreeMap<(u64, u64), Value>) {
    let turn = data.get("turn").and_then(Value::as_u64).unwrap_or(0);
    let step = data.get("step").and_then(Value::as_u64).unwrap_or(0);
    let Some(timing) = timings.get(&(turn, step)) else {
        return;
    };
    usage.first_token_ms = timing.get("firstTokenMs").and_then(Value::as_u64);
    usage.decode_ms = timing.get("decodeMs").and_then(Value::as_u64);
    usage.duration_ms = timing.get("durationMs").and_then(Value::as_u64);
    if usage.provider.is_none() {
        usage.provider = timing
            .get("provider")
            .and_then(Value::as_str)
            .map(str::to_string);
    }
    if usage.model.is_none() {
        usage.model = timing
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_string);
    }
}

/// Same usage object the main-agent transcript paints: billed buckets, route,
/// and the `xgrass/timing` overlay. Worker-report `taskUsage` is already
/// complete, so it is not overwritten by the parent turn's timing.
fn usage_view_from_event(data: &Value, timings: &BTreeMap<(u64, u64), Value>) -> Option<UsageView> {
    if let Some(task_usage) = data.get("taskUsage") {
        return task_usage_view(task_usage);
    }
    let usage = data.get("usage").and_then(|usage| {
        serde_json::from_value::<xgrass_harness::llm::TokenUsage>(usage.clone()).ok()
    })?;
    let billed_output = usage.billed_output();
    let total = usage
        .total_tokens
        .unwrap_or_else(|| usage.billed_input() + billed_output);
    let (provider, model) = assistant_route(data);
    let mut view = UsageView {
        input_tokens: usage.input_tokens,
        cache_read_tokens: usage.cache_read_tokens.filter(|value| *value > 0),
        cache_write_tokens: usage.cache_write_tokens.filter(|value| *value > 0),
        total_tokens: total,
        output_tokens: billed_output,
        provider,
        model,
        first_token_ms: None,
        decode_ms: None,
        duration_ms: None,
    };
    overlay_timing(&mut view, data, timings);
    Some(view)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolItem {
    id: String,
    name: String,
    args: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(default)]
    is_error: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<Value>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkerSummaryView {
    title: String,
    summary: String,
    files: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    citations: Vec<Value>,
}

fn worker_summary_view_at(
    events: &[xgrass_harness::session::SessionEvent],
    index: usize,
) -> Option<WorkerSummaryView> {
    let data = &events.get(index)?.data;
    let summary = data.get("summary").and_then(Value::as_str)?;
    let mut citations = data
        .get("citations")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if citations.is_empty() {
        // Older logs did not persist the per-delivery source snapshot. Tool
        // results between the previous summary and this one belong only to
        // this summary, so backfill that bounded span without rewriting logs.
        citations = harvest_citations_for_summary_at(events, index);
    }
    Some(WorkerSummaryView {
        title: data
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        summary: summary.to_string(),
        files: data
            .get("files")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        citations,
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UsageView {
    input_tokens: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    cache_read_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cache_write_tokens: Option<u64>,
    total_tokens: u64,
    output_tokens: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    first_token_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    decode_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_ms: Option<u64>,
}

/// Whole-log totals for the composer footer: turn/step counts, summed timing
/// and billing buckets, plus the last occupancy sample.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionStatsView {
    turns: u64,
    steps: u64,
    llm_ms: u64,
    ttft_ms: u64,
    ttft_steps: u64,
    decode_ms: u64,
    decode_tokens: u64,
    input_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
    output_tokens: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pressure_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    context_window: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    system_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    skills_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mcp_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subagent_tokens: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "role",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum TranscriptItem {
    User {
        text: String,
        timestamp: i64,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<AttachmentRef>,
        #[serde(skip_serializing_if = "Option::is_none")]
        reminder: Option<Value>,
        /// Composed with the `/计划` chip; older sessions have no flag.
        #[serde(default, skip_serializing_if = "is_false")]
        plan: bool,
    },
    /// A settled background job. Both the live `ChatEvent::Job` and this
    /// replayed item feed the same `JobCard`, so a reload cannot lose the card.
    Job {
        job_id: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        job_kind: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        label: String,
        status: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        output: Option<String>,
        timestamp: i64,
    },
    /// One checkpoint that replaced an older span of the surface. The folded
    /// row shows the count; expanding reveals the summary body.
    Compact {
        timestamp: i64,
        count: usize,
        summary: String,
    },
    Assistant {
        /// Session event seq; the overlay uses it to load one process row.
        #[serde(default)]
        seq: u64,
        text: String,
        thinking: String,
        timestamp: i64,
        #[serde(default)]
        tools: Vec<ToolItem>,
        stop_reason: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        usage: Option<UsageView>,
        /// Completion card published with a worker report, replayed as its own
        /// row instead of merging into a neighboring assistant turn.
        #[serde(skip_serializing_if = "Option::is_none")]
        task_report: Option<Value>,
        /// Workspace changes this turn (or its worker report) made, embedded
        /// so reloaded transcripts still render the changed-files card/diff.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace_changes: Option<Value>,
        /// Worker `summary` published for this round, attached to the
        /// preceding assistant reply in the child transcript.
        #[serde(skip_serializing_if = "Option::is_none")]
        worker_summary: Option<WorkerSummaryView>,
        /// App-to-lead messages delivered with this turn, shown as
        /// `AppMessageCard`; absent in older histories.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        app_messages: Vec<AppMessageRecord>,
        /// Collapsed process-row buckets. Present on task-preview outlines so
        /// the overlay can paint “已完成 + N 条命令” before tools load.
        #[serde(skip_serializing_if = "Option::is_none")]
        process: Option<ProcessCounts>,
        /// `present` deliveries for the outline so task preview can paint file
        /// cards without loading tool bodies.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        presented: Vec<Value>,
    },
}

/// Tool-name buckets that match `processCounts` in the desktop UI.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessCounts {
    #[serde(skip_serializing_if = "is_zero")]
    pub commands: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub edits: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub thoughts: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub reads: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub tools: u64,
    /// True when tool bodies were omitted and can be fetched by `seq`.
    #[serde(skip_serializing_if = "is_false")]
    pub pending: bool,
}

impl ProcessCounts {
    fn is_empty(&self) -> bool {
        self.commands == 0
            && self.edits == 0
            && self.thoughts == 0
            && self.reads == 0
            && self.tools == 0
    }

    fn add_tool(&mut self, name: &str) {
        match process_bucket(name) {
            ProcessBucket::Commands => self.commands += 1,
            ProcessBucket::Edits => self.edits += 1,
            ProcessBucket::Reads => self.reads += 1,
            ProcessBucket::Tools => self.tools += 1,
        }
    }

    fn add_thought(&mut self) {
        self.thoughts += 1;
    }
}

enum ProcessBucket {
    Commands,
    Edits,
    Reads,
    Tools,
}

fn process_bucket(name: &str) -> ProcessBucket {
    if name == "read" || name == "read_image" {
        return ProcessBucket::Reads;
    }
    if name == "write" || name == "edit" || name == "apply_patch" {
        return ProcessBucket::Edits;
    }
    if name == "bash"
        || name == "powershell"
        || name == "pwsh"
        || name == "exec_command"
        || name == "write_stdin"
        || name.starts_with("terminal_")
    {
        return ProcessBucket::Commands;
    }
    ProcessBucket::Tools
}

/// Rounds of chat per lazy-history page. A round is one human prompt plus the
/// assistant/tool events that follow it, the same unit as the footer's “N 轮”.
/// Compaction spans are not page cuts; the raw log still holds every original.
const HISTORY_PAGE: usize = 10;

/// One lazy-history slice: the raw seqs to render plus the cursor for the
/// next older page.
struct HistoryPage {
    surface: Vec<u64>,
    has_more: bool,
    before_seq: Option<u64>,
}

/// One conversation round. `user_seq` stays the human prompt even when a
/// leading notice had to ride along before the first prompt in the log.
struct Round {
    user_seq: u64,
    surface: Vec<u64>,
}

fn is_display_event(event: &xgrass_harness::session::SessionEvent) -> bool {
    matches!(
        event.kind.as_str(),
        "user/message" | "assistant/message" | "tool/result"
    )
}

fn is_human_user(event: &xgrass_harness::session::SessionEvent) -> bool {
    event.kind == "user/message"
        && event
            .data
            .get("source")
            .and_then(|source| source.get("kind"))
            .and_then(Value::as_str)
            == Some("user")
}

fn is_checkpoint(event: &xgrass_harness::session::SessionEvent) -> bool {
    event.kind == "user/message"
        && event
            .data
            .get("source")
            .and_then(|source| source.get("kind"))
            .and_then(Value::as_str)
            == Some("compact-checkpoint")
}

fn compact_item(
    timestamp: i64,
    content: &[ContentBlock],
    source: &MessageSource,
) -> Option<TranscriptItem> {
    if source.kind != "compact-checkpoint" {
        return None;
    }
    let text = content
        .iter()
        .filter_map(ContentBlock::as_text)
        .collect::<Vec<_>>()
        .join("\n");
    Some(TranscriptItem::Compact {
        timestamp,
        count: source
            .extra
            .get("compactedCount")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize,
        summary: xgrass_harness::compaction::summary_body(&text).unwrap_or(text),
    })
}

fn is_surface_replacement(event: &xgrass_harness::session::SessionEvent) -> bool {
    event.surface_op.as_ref().is_some_and(|op| {
        op.get("op").and_then(Value::as_str) == Some("replace") || op.as_str() == Some("replace")
    })
}

/// Split the raw log into conversation rounds. A new round starts at each
/// human prompt; everything after it (assistant replies, tool results, job
/// notices, compaction checkpoints) belongs to that round until the next
/// prompt. Compaction prune replacements are skipped so original tool
/// results stay visible; the checkpoint row itself stays in the transcript.
fn conversation_rounds(events: &[xgrass_harness::session::SessionEvent]) -> Vec<Round> {
    let mut rounds: Vec<Round> = Vec::new();
    // Display events before the first human prompt (usually a job notice)
    // stay with the first round instead of becoming an unpaged orphan.
    let mut leading: Vec<u64> = Vec::new();
    for event in events {
        // Checkpoints use SurfaceOp::Replace, but they are the fold row the
        // chat should keep. Attach them to the preceding round (or leading).
        if is_checkpoint(event) {
            if let Some(round) = rounds.last_mut() {
                round.surface.push(event.seq);
            } else {
                leading.push(event.seq);
            }
            continue;
        }
        // Original-history pages skip compaction/prune replacement copies;
        // the original tool results stay visible.
        if !is_display_event(event) || is_surface_replacement(event) {
            continue;
        }
        if is_human_user(event) {
            let mut surface = std::mem::take(&mut leading);
            surface.push(event.seq);
            rounds.push(Round {
                user_seq: event.seq,
                surface,
            });
        } else if let Some(round) = rounds.last_mut() {
            round.surface.push(event.seq);
        } else {
            leading.push(event.seq);
        }
    }
    if !leading.is_empty() {
        let user_seq = leading[0];
        rounds.push(Round {
            user_seq,
            surface: leading,
        });
    }
    rounds
}

fn page_from_rounds(rounds: &[Round], start: usize) -> HistoryPage {
    let page = &rounds[start..];
    HistoryPage {
        surface: page
            .iter()
            .flat_map(|round| round.surface.iter().copied())
            .collect(),
        has_more: start > 0,
        before_seq: page.first().map(|round| round.user_seq),
    }
}

/// The boot slice: the last [`HISTORY_PAGE`] rounds of the original chat.
fn latest_page(events: &[xgrass_harness::session::SessionEvent]) -> HistoryPage {
    let rounds = conversation_rounds(events);
    let start = rounds.len().saturating_sub(HISTORY_PAGE);
    page_from_rounds(&rounds, start)
}

/// The page before `before_seq`: the [`HISTORY_PAGE`] rounds whose prompt is
/// older than the cursor. Rounds stay intact so a tool result never lands on a
/// different page from its call.
fn older_page(events: &[xgrass_harness::session::SessionEvent], before_seq: u64) -> HistoryPage {
    let rounds: Vec<Round> = conversation_rounds(events)
        .into_iter()
        .filter(|round| round.user_seq < before_seq)
        .collect();
    let start = rounds.len().saturating_sub(HISTORY_PAGE);
    page_from_rounds(&rounds, start)
}

pub fn build(
    events: &[xgrass_harness::session::SessionEvent],
    surface: &[u64],
    schedules: &[ScheduleRecord],
) -> Value {
    let items = transcript_items(events, surface);
    json!({
        "messages": items,
        "schedules": schedules,
        "stats": session_stats(events),
    })
}

/// Boot payload: the last [`HISTORY_PAGE`] conversation rounds from the raw
/// log. Footer stats still fold the whole log.
pub fn build_latest(
    events: &[xgrass_harness::session::SessionEvent],
    schedules: &[ScheduleRecord],
) -> Value {
    let page = latest_page(events);
    let items = transcript_items(events, &page.surface);
    json!({
        "messages": items,
        "schedules": schedules,
        "stats": session_stats(events),
        "hasMore": page.has_more,
        "beforeSeq": page.before_seq,
    })
}

/// Whole-log occupancy for the task overlay footer, same buckets as the lead.
pub fn child_session_stats(events: &[xgrass_harness::session::SessionEvent]) -> Value {
    json!(session_stats(events))
}

/// Fill the overlay occupancy denominator when the child log has usage but no
/// `request/context` window, or the session is still empty.
pub fn ensure_stats_context_window(stats: &mut Value, window: Option<u64>) {
    let Some(window) = window else {
        return;
    };
    if stats.is_null() {
        *stats = json!({ "contextWindow": window });
        return;
    }
    let Some(object) = stats.as_object_mut() else {
        return;
    };
    match object.get("contextWindow").and_then(Value::as_u64) {
        Some(existing) if existing > 0 => {}
        _ => {
            object.insert("contextWindow".into(), json!(window));
        }
    }
}

/// Child-session overlay outline: last [`HISTORY_PAGE`] rounds plus the newest
/// worker summary. Assistant rows keep final replies and process-count buckets,
/// not tool bodies. The overlay paints this first, then loads process rows
/// (including while the task is still running).
pub fn build_task_preview(events: &[xgrass_harness::session::SessionEvent]) -> (Value, Value) {
    let page = latest_page(events);
    let messages = json!(transcript_outline(events, &page.surface));
    (messages, preview_summary(events))
}

/// Default `/preview` payload for clients that still need tool bodies (Android).
pub fn build_task_preview_full(events: &[xgrass_harness::session::SessionEvent]) -> (Value, Value) {
    let page = latest_page(events);
    let messages = json!(transcript_items(events, &page.surface));
    (messages, preview_summary(events))
}

/// Adapt a task preview for a task the user created by hand, where the plain
/// reply is the answer. Each round carries its own sources and changed files,
/// and a `summary` older than the page is dropped so clients do not append it
/// after newer replies.
pub(crate) fn adapt_manual_preview(
    events: &[xgrass_harness::session::SessionEvent],
    messages: &mut Value,
    summary: &mut Value,
) {
    let Some(items) = messages.as_array_mut() else {
        return;
    };
    let has_summary = |item: &Value| item.get("workerSummary").is_some_and(|v| !v.is_null());
    if !items.iter().any(has_summary) {
        *summary = Value::Null;
    }
    let rows: HashMap<u64, usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| item["role"] == "assistant")
        .filter_map(|(index, item)| Some((item.get("seq")?.as_u64()?, index)))
        .collect();
    let mut start = 0;
    while start < events.len() {
        let end = events[start + 1..]
            .iter()
            .position(is_human_user)
            .map_or(events.len(), |offset| start + 1 + offset);
        let round = &events[start..end];
        start = end;
        let mut last_row = None;
        let mut by_turn: HashMap<u64, usize> = HashMap::new();
        for (offset, event) in round.iter().enumerate() {
            if let Some(&row) = rows.get(&event.seq) {
                last_row = Some(row);
                if let Some(turn) = event.data.get("turn").and_then(Value::as_u64) {
                    by_turn.insert(turn, row);
                }
            }
            let Some(row) = last_row else {
                continue;
            };
            if event.kind == "subagent/summary" && has_summary(&items[row]) {
                let recorded = event
                    .data
                    .get("citations")
                    .and_then(Value::as_array)
                    .is_some_and(|citations| !citations.is_empty());
                if !recorded {
                    // The generic backfill reaches into earlier plain rounds.
                    let own = json!(harvest_citations_span(&round[..offset]));
                    if let Some(view) = items[row]["workerSummary"].as_object_mut() {
                        if own.as_array().is_some_and(|list| list.is_empty()) {
                            view.remove("citations");
                        } else {
                            view.insert("citations".into(), own.clone());
                        }
                    }
                    let newest = events
                        .iter()
                        .rfind(|e| e.kind == "subagent/summary")
                        .is_some_and(|e| e.seq == event.seq);
                    if newest {
                        if let Some(view) = summary.as_object_mut() {
                            view.insert("citations".into(), own);
                        }
                    }
                }
            }
        }
        let Some(last_row) = last_row else {
            continue;
        };
        let citations = harvest_citations_span(round);
        if !citations.is_empty() {
            items[last_row]["citations"] = json!(citations);
        }
        for event in round.iter().filter(|e| e.kind == "workspace/changes") {
            let row = event
                .data
                .get("turn")
                .and_then(Value::as_u64)
                .and_then(|turn| by_turn.get(&turn).copied())
                .unwrap_or(last_row);
            items[row]["workspaceChanges"] = event.data.clone();
        }
    }
}

/// One expanded process row: thinking plus tool calls/results for `seq`.
pub fn build_task_preview_turn(
    events: &[xgrass_harness::session::SessionEvent],
    seq: u64,
) -> Option<Value> {
    let surface = turn_surface(events, seq)?;
    let items = transcript_items(events, &surface);
    let item = items.into_iter().find(|item| match item {
        TranscriptItem::Assistant { seq: item_seq, .. } => *item_seq == seq,
        _ => false,
    })?;
    match item {
        TranscriptItem::Assistant {
            seq,
            thinking,
            tools,
            ..
        } => Some(json!({
            "seq": seq,
            "thinking": thinking,
            "tools": tools,
        })),
        _ => None,
    }
}

fn preview_summary(events: &[xgrass_harness::session::SessionEvent]) -> Value {
    let Some(index) = events
        .iter()
        .rposition(|event| event.kind == "subagent/summary")
    else {
        return Value::Null;
    };
    let mut summary = events[index].data.clone();
    if let Some(object) = summary.as_object_mut() {
        let has_citations = object
            .get("citations")
            .and_then(Value::as_array)
            .is_some_and(|citations| !citations.is_empty());
        if !has_citations {
            let citations = harvest_citations_for_summary_at(events, index);
            if !citations.is_empty() {
                object.insert("citations".into(), json!(citations));
            }
        }
    }
    summary
}

fn turn_surface(events: &[xgrass_harness::session::SessionEvent], seq: u64) -> Option<Vec<u64>> {
    let start = events.iter().position(|event| event.seq == seq)?;
    if events[start].kind != "assistant/message" && events[start].kind != "assistant/attempt" {
        return None;
    }
    let mut surface = vec![seq];
    for event in events.iter().skip(start + 1) {
        if event.kind == "assistant/message" || is_human_user(event) {
            break;
        }
        if event.kind == "tool/result" {
            surface.push(event.seq);
        }
    }
    Some(surface)
}

/// Session logs usually omit `stopReason` on `assistant/message` (the model
/// finish, not the user action). Replay must still keep aborted / interrupted
/// turns from looking like they completed after a harness restart.
fn assistant_stop_reason_from_message(data: &Value) -> String {
    if data.get("interrupted").and_then(Value::as_bool) == Some(true) {
        return "aborted".into();
    }
    data.get("stopReason")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or("stop")
        .to_string()
}

fn map_turn_end_to_stop(kind: Option<&str>) -> Option<&'static str> {
    match kind {
        Some("aborted") => Some("aborted"),
        Some("interrupted") => Some("interrupted"),
        Some("error") | Some("blocked") => Some("error"),
        _ => None,
    }
}

fn stop_reason_rank(reason: &str) -> u8 {
    match reason {
        "aborted" => 4,
        "interrupted" => 3,
        "error" => 2,
        "stop" | "tool" | "end_turn" | "" => 0,
        _ => 1,
    }
}

/// Overlay `turn/end` (and crash-orphaned open turns) onto the assistant rows
/// of that turn so a reload cannot rewrite 已停止 / 已暂停 as 已完成.
fn overlay_turn_stop_reasons(
    items: &mut [TranscriptItem],
    events: &[xgrass_harness::session::SessionEvent],
) {
    let mut seq_to_turn: HashMap<u64, u64> = HashMap::new();
    let mut turn_reason: HashMap<u64, String> = HashMap::new();
    let mut turn_error: HashMap<u64, String> = HashMap::new();
    let mut open_turn: Option<u64> = None;
    for event in events {
        match event.kind.as_str() {
            "turn/start" => {
                if let Some(turn) = event.data.get("turn").and_then(Value::as_u64) {
                    if let Some(prev) = open_turn.take() {
                        turn_reason
                            .entry(prev)
                            .or_insert_with(|| "interrupted".into());
                    }
                    open_turn = Some(turn);
                }
            }
            "turn/end" => {
                let turn = event.data.get("turn").and_then(Value::as_u64);
                let kind = event
                    .data
                    .get("reason")
                    .and_then(|reason| reason.get("kind"))
                    .and_then(Value::as_str);
                if let Some(turn) = turn {
                    if let Some(reason) = map_turn_end_to_stop(kind) {
                        if reason == "error" {
                            if let Some(message) = reason_value_error_message(event) {
                                turn_error.insert(turn, message);
                            }
                        }
                        turn_reason.insert(turn, reason.into());
                    }
                    if open_turn == Some(turn) {
                        open_turn = None;
                    }
                }
            }
            "assistant/message" | "assistant/attempt" => {
                if let Some(turn) = event.data.get("turn").and_then(Value::as_u64).or(open_turn) {
                    seq_to_turn.insert(event.seq, turn);
                }
            }
            _ => {}
        }
    }
    if let Some(turn) = open_turn {
        turn_reason
            .entry(turn)
            .or_insert_with(|| "interrupted".into());
    }
    for item in items {
        let TranscriptItem::Assistant {
            seq,
            stop_reason,
            error,
            ..
        } = item
        else {
            continue;
        };
        let Some(turn) = seq_to_turn.get(seq) else {
            continue;
        };
        let Some(reason) = turn_reason.get(turn) else {
            continue;
        };
        if stop_reason_rank(reason) > stop_reason_rank(stop_reason) {
            *stop_reason = reason.clone();
        }
        if error.is_none() {
            if let Some(message) = turn_error.get(turn) {
                *error = Some(message.clone());
            }
        }
    }
}

fn reason_value_error_message(event: &xgrass_harness::session::SessionEvent) -> Option<String> {
    event
        .data
        .get("reason")
        .and_then(|reason| reason.get("error"))
        .and_then(|error| error.get("message"))
        .and_then(Value::as_str)
        .filter(|message| !message.is_empty())
        .map(str::to_string)
}

/// Attempt seqs for failed terminal rounds. An attempt followed by a successful
/// `assistant/message` in the same human round is a retry and stays hidden.
fn failed_attempt_seqs(
    events: &[xgrass_harness::session::SessionEvent],
    surface: &[u64],
) -> std::collections::HashSet<u64> {
    let mut result = std::collections::HashSet::new();
    let first_surface = surface.iter().min().copied();
    let page_end = surface
        .iter()
        .max()
        .copied()
        .map(|max_seq| {
            events
                .iter()
                .filter(|event| event.seq > max_seq && is_human_user(event))
                .map(|event| event.seq)
                .min()
                .unwrap_or(u64::MAX)
        })
        .unwrap_or(u64::MAX);
    let in_page = |seq: u64| match first_surface {
        Some(start) => seq >= start && seq < page_end,
        None => true,
    };
    let mut candidate: Option<u64> = None;
    for event in events {
        if is_human_user(event) {
            if let Some(seq) = candidate.take() {
                result.insert(seq);
            }
            continue;
        }
        match event.kind.as_str() {
            "assistant/message" => {
                candidate = None;
            }
            "assistant/attempt" => {
                if in_page(event.seq) && event.data.get("message").is_some() {
                    candidate = Some(event.seq);
                }
            }
            _ => {}
        }
    }
    if let Some(seq) = candidate {
        result.insert(seq);
    }
    result
}

fn outline_attempt_item(event: &xgrass_harness::session::SessionEvent) -> Option<TranscriptItem> {
    let (text, mut process, presented) = outline_from_assistant(&event.data)?;
    process.pending = true;
    Some(TranscriptItem::Assistant {
        seq: event.seq,
        text,
        thinking: String::new(),
        timestamp: event.time,
        tools: Vec::new(),
        stop_reason: "stop".into(),
        error: None,
        usage: None,
        task_report: None,
        workspace_changes: None,
        worker_summary: None,
        app_messages: Vec::new(),
        process: Some(process),
        presented,
    })
}

fn transcript_attempt_item(
    event: &xgrass_harness::session::SessionEvent,
    timings: &BTreeMap<(u64, u64), Value>,
) -> Option<TranscriptItem> {
    let value = event.data.get("message")?;
    let message = serde_json::from_value::<Message>(value.clone()).ok()?;
    let Message::Assistant { content, .. } = &message else {
        return None;
    };
    let mut text = String::new();
    let mut thinking = String::new();
    let mut tools = Vec::new();
    for block in content {
        match block {
            ContentBlock::Text { text: value } => text.push_str(value),
            ContentBlock::Reasoning { text: value } => thinking.push_str(value),
            ContentBlock::ToolCall {
                id,
                name,
                arguments,
            } => tools.push(ToolItem {
                id: id.clone(),
                name: name.clone(),
                args: serde_json::from_str(arguments).unwrap_or_else(|_| json!({})),
                content: None,
                is_error: false,
                details: None,
            }),
            _ => {}
        }
    }
    Some(TranscriptItem::Assistant {
        seq: event.seq,
        text,
        thinking,
        timestamp: event.time,
        tools,
        stop_reason: "stop".into(),
        error: None,
        usage: usage_view_from_event(&event.data, timings),
        task_report: None,
        workspace_changes: None,
        worker_summary: None,
        app_messages: Vec::new(),
        process: None,
        presented: Vec::new(),
    })
}

fn transcript_outline(
    events: &[xgrass_harness::session::SessionEvent],
    surface: &[u64],
) -> Vec<TranscriptItem> {
    let mut items: Vec<TranscriptItem> = Vec::new();
    let mut last_round_assistant: Option<usize> = None;
    let timings = collect_timings(events);
    let failed_attempts = failed_attempt_seqs(events, surface);
    let surface_set: std::collections::HashSet<u64> = surface.iter().copied().collect();
    let first_surface = surface.iter().min().copied();
    let page_end = surface
        .iter()
        .max()
        .copied()
        .map(|max_seq| {
            events
                .iter()
                .filter(|event| event.seq > max_seq && is_human_user(event))
                .map(|event| event.seq)
                .min()
                .unwrap_or(u64::MAX)
        })
        .unwrap_or(u64::MAX);
    let summary_in_page = |seq: u64| match first_surface {
        Some(start) => seq >= start && seq < page_end,
        None => true,
    };

    for (event_index, event) in events.iter().enumerate() {
        if is_human_user(event) {
            last_round_assistant = None;
        }
        if event.kind == "subagent/summary" {
            if !summary_in_page(event.seq) {
                continue;
            }
            let Some(summary) = worker_summary_view_at(events, event_index) else {
                continue;
            };
            if let Some(index) = last_round_assistant {
                if let Some(TranscriptItem::Assistant { worker_summary, .. }) = items.get_mut(index)
                {
                    *worker_summary = Some(summary);
                    continue;
                }
            }
            items.push(TranscriptItem::Assistant {
                seq: event.seq,
                text: String::new(),
                thinking: String::new(),
                timestamp: event.time,
                tools: Vec::new(),
                stop_reason: "stop".into(),
                error: None,
                usage: None,
                task_report: None,
                workspace_changes: None,
                worker_summary: Some(summary),
                app_messages: Vec::new(),
                process: None,
                presented: Vec::new(),
            });
            last_round_assistant = Some(items.len() - 1);
            continue;
        }
        if event.kind == "assistant/attempt" && failed_attempts.contains(&event.seq) {
            if let Some(item) = outline_attempt_item(event) {
                items.push(item);
            }
            continue;
        }
        if !surface_set.contains(&event.seq) {
            continue;
        }
        match event.kind.as_str() {
            "user/message" => {
                let Ok(message) = serde_json::from_value::<Message>(event.data.clone()) else {
                    continue;
                };
                let Message::User {
                    content, source, ..
                } = message
                else {
                    continue;
                };
                if let Some(item) = compact_item(event.time, &content, &source) {
                    items.push(item);
                    continue;
                }
                if source.kind != "user" {
                    continue;
                }
                let (text, attachments) = split_attachments(&content);
                let reminder = parse_reminder(&text);
                items.push(TranscriptItem::User {
                    text,
                    timestamp: event.time,
                    attachments,
                    reminder,
                    plan: source
                        .extra
                        .get("plan")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                });
            }
            "assistant/message" => {
                let Some((text, mut process, presented)) = outline_from_assistant(&event.data)
                else {
                    continue;
                };
                if !process.is_empty() {
                    process.pending = true;
                }
                let stop_reason = assistant_stop_reason_from_message(&event.data);
                let usage = usage_view_from_event(&event.data, &timings);
                items.push(TranscriptItem::Assistant {
                    seq: event.seq,
                    text,
                    thinking: String::new(),
                    timestamp: event.time,
                    tools: Vec::new(),
                    stop_reason,
                    error: None,
                    usage,
                    task_report: event.data.get("taskReport").cloned(),
                    workspace_changes: event
                        .data
                        .get("workspaceChanges")
                        .filter(|value| !value.is_null())
                        .cloned(),
                    worker_summary: None,
                    app_messages: Vec::new(),
                    process: if process.is_empty() {
                        None
                    } else {
                        Some(process)
                    },
                    presented,
                });
                last_round_assistant = Some(items.len() - 1);
            }
            _ => {}
        }
    }
    overlay_turn_stop_reasons(&mut items, events);
    items
}

fn outline_from_assistant(data: &Value) -> Option<(String, ProcessCounts, Vec<Value>)> {
    let content = data
        .get("message")
        .and_then(|message| message.get("content"))
        .and_then(Value::as_array)?;
    let mut text = String::new();
    let mut process = ProcessCounts::default();
    let mut presented = Vec::new();
    for block in content {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(value) = block.get("text").and_then(Value::as_str) {
                    text.push_str(value);
                }
            }
            Some("reasoning") => {
                if block
                    .get("text")
                    .and_then(Value::as_str)
                    .is_some_and(|value| !value.trim().is_empty())
                {
                    process.add_thought();
                }
            }
            Some("tool-call") => {
                if let Some(name) = block.get("name").and_then(Value::as_str) {
                    process.add_tool(name);
                    if name == "present" {
                        merge_presented(&mut presented, present_files_from_call(block));
                    }
                }
            }
            _ => {}
        }
    }
    Some((text, process, presented))
}

fn present_files_from_call(block: &Value) -> Vec<Value> {
    let arguments = match block.get("arguments") {
        Some(Value::String(raw)) => serde_json::from_str(raw).unwrap_or(Value::Null),
        Some(other) => other.clone(),
        None => return Vec::new(),
    };
    if let Some(files) = arguments.get("files").and_then(Value::as_array) {
        return files
            .iter()
            .filter(|file| {
                file.get("path")
                    .and_then(Value::as_str)
                    .is_some_and(|path| !path.trim().is_empty())
            })
            .cloned()
            .collect();
    }
    let Some(path) = arguments
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|path| !path.is_empty())
    else {
        return Vec::new();
    };
    let mut file = serde_json::Map::new();
    file.insert("path".into(), json!(path));
    if let Some(description) = arguments
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        file.insert("description".into(), json!(description));
    }
    vec![Value::Object(file)]
}

/// Slash-unify a presented path so relative `present` args and canonical
/// tool results compare as the same file.
pub(crate) fn presented_path_key(path: &str) -> String {
    let mut value = path.trim().replace('\\', "/");
    if let Some(rest) = value.strip_prefix("//?/") {
        value = rest.to_string();
    } else if let Some(rest) = value.strip_prefix("//./") {
        value = rest.to_string();
    }
    if value.len() >= 2 && value.as_bytes()[1] == b':' && value.as_bytes()[0].is_ascii_alphabetic()
    {
        let drive = value.as_bytes()[0].to_ascii_uppercase() as char;
        value.replace_range(..1, &drive.to_string());
    }
    let drive = value.len() >= 2
        && value.as_bytes()[1] == b':'
        && value.as_bytes()[0].is_ascii_alphabetic();
    let unc = value.starts_with("//");
    let absolute = value.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in value.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." && !parts.is_empty() && parts.last() != Some(&"..") {
            parts.pop();
            continue;
        }
        parts.push(part);
    }
    let joined = parts.join("/");
    if unc {
        format!("//{joined}")
    } else if !drive && absolute {
        format!("/{joined}")
    } else {
        joined
    }
}

fn looks_windows_path(path: &str) -> bool {
    path.len() >= 2 && path.as_bytes()[1] == b':' && path.as_bytes()[0].is_ascii_alphabetic()
}

/// True when two declarations name the same file, even if one path is relative.
pub(crate) fn presented_paths_match(a: &str, b: &str) -> bool {
    let left = presented_path_key(a);
    let right = presented_path_key(b);
    if left.is_empty() || right.is_empty() {
        return false;
    }
    if left == right {
        return true;
    }
    let windows = looks_windows_path(&left) || looks_windows_path(&right);
    if windows && left.eq_ignore_ascii_case(&right) {
        return true;
    }
    let (longer, shorter) = if left.len() >= right.len() {
        (left, right)
    } else {
        (right, left)
    };
    let suffix = if shorter.starts_with('/') {
        shorter.clone()
    } else {
        format!("/{shorter}")
    };
    if windows {
        longer
            .to_ascii_lowercase()
            .ends_with(&suffix.to_ascii_lowercase())
    } else {
        longer.ends_with(&suffix)
    }
}

fn presented_basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn presented_task_id(value: &Value) -> Option<i64> {
    value
        .get("taskId")
        .and_then(Value::as_i64)
        .filter(|task_id| *task_id > 0)
}

/// Same physical delivery: path equivalence, or the same task's file name when
/// a Windows absolute path and a relative declaration lost their suffix match.
fn presented_references_match(existing: &Value, incoming: &Value, path: &str) -> bool {
    let existing_path = existing.get("path").and_then(Value::as_str).unwrap_or("");
    let existing_task = presented_task_id(existing);
    let incoming_task = presented_task_id(incoming);
    if existing_task.is_some() && incoming_task.is_some() && existing_task != incoming_task {
        return false;
    }
    if presented_paths_match(existing_path, path) {
        return true;
    }
    let (Some(left_task), Some(right_task)) = (existing_task, incoming_task) else {
        return false;
    };
    if left_task != right_task {
        return false;
    }
    let left_name = presented_basename(existing_path);
    let right_name = presented_basename(path);
    if left_name.is_empty() || right_name.is_empty() {
        return false;
    }
    let left_key = presented_path_key(existing_path);
    let right_key = presented_path_key(path);
    if looks_windows_path(&left_key) || looks_windows_path(&right_key) {
        left_name.eq_ignore_ascii_case(right_name)
    } else {
        left_name == right_name
    }
}

fn is_absolute_presented_path(path: &str) -> bool {
    let key = presented_path_key(path);
    key.starts_with('/') || looks_windows_path(&key)
}

/// Prefer a canonical absolute path over a relative declaration of the same file.
pub(crate) fn prefer_presented_path<'a>(current: &'a str, incoming: &'a str) -> &'a str {
    let current_abs = is_absolute_presented_path(current);
    let incoming_abs = is_absolute_presented_path(incoming);
    if current_abs != incoming_abs {
        return if current_abs { current } else { incoming };
    }
    if presented_path_key(incoming).len() > presented_path_key(current).len() {
        incoming
    } else {
        current
    }
}

fn merge_one_presented(current: &mut Vec<Value>, file: Value) {
    let Some(path) = file.get("path").and_then(Value::as_str).map(str::to_string) else {
        return;
    };
    if let Some(index) = current
        .iter()
        .position(|item| presented_references_match(item, &file, &path))
    {
        let kept_path = current[index]
            .get("path")
            .and_then(Value::as_str)
            .map(|existing| prefer_presented_path(existing, &path).to_string())
            .unwrap_or_else(|| path.clone());
        let kept_desc = file
            .get("description")
            .cloned()
            .or_else(|| current[index].get("description").cloned());
        let kept_task = file
            .get("taskId")
            .cloned()
            .or_else(|| current[index].get("taskId").cloned());
        current[index] = file;
        if let Some(object) = current[index].as_object_mut() {
            object.insert("path".into(), json!(kept_path));
            match kept_desc {
                Some(description) => {
                    object.insert("description".into(), description);
                }
                None => {
                    object.remove("description");
                }
            }
            match kept_task {
                Some(task_id) => {
                    object.insert("taskId".into(), task_id);
                }
                None => {
                    object.remove("taskId");
                }
            }
        }
        return;
    }
    current.push(file);
}

/// Deduplicate presented files by equivalent path; a later description wins.
pub(crate) fn merge_presented(current: &mut Vec<Value>, incoming: Vec<Value>) {
    let source: Vec<Value> = current.drain(..).chain(incoming).collect();
    for file in source {
        merge_one_presented(current, file);
    }
}

/// One older page rebuilt from the raw log, never from the current surface
/// (compaction replacements already removed those seqs).
pub fn build_older(events: &[xgrass_harness::session::SessionEvent], before_seq: u64) -> Value {
    let page = older_page(events, before_seq);
    let items = transcript_items(events, &page.surface);
    json!({
        "messages": items,
        "hasMore": page.has_more,
        "beforeSeq": page.before_seq,
    })
}

/// Replace task-card statuses with the authoritative SQLite row. A crash
/// leaves the JSONL card at `running` even though the task was reclaimed (and
/// possibly resumed), so every dispatch card and completion card is patched by
/// `taskId`.
pub fn overlay_task_statuses(payload: &mut Value, statuses: &HashMap<i64, String>) {
    if statuses.is_empty() {
        return;
    }
    let Some(items) = payload.get_mut("messages").and_then(Value::as_array_mut) else {
        return;
    };
    for item in items {
        if let Some(report) = item.get_mut("taskReport") {
            overlay_card(report, statuses);
        }
        let Some(tools) = item.get_mut("tools").and_then(Value::as_array_mut) else {
            continue;
        };
        for tool in tools {
            let Some(details) = tool.get_mut("details") else {
                continue;
            };
            if let Some(card) = details.get_mut("taskCard") {
                overlay_card(card, statuses);
            }
            if let Some(cards) = details.get_mut("taskCards").and_then(Value::as_array_mut) {
                for card in cards {
                    overlay_card(card, statuses);
                }
            }
        }
    }
}

fn overlay_card(card: &mut Value, statuses: &HashMap<i64, String>) {
    let Some(status) = card
        .get("taskId")
        .and_then(Value::as_i64)
        .and_then(|task_id| statuses.get(&task_id))
    else {
        return;
    };
    if let Some(object) = card.as_object_mut() {
        object.insert("status".into(), json!(status));
    }
}

/// Sources gathered from a session's tool results. The web/KB catalogue is
/// rebuilt per round, so a later call overwrites the same index: the final
/// summary's numbers always point at the sources it actually cited.
pub(crate) fn harvest_citations(events: &[xgrass_harness::session::SessionEvent]) -> Vec<Value> {
    harvest_citations_span(events)
}

fn merge_citation(existing: Option<&Value>, incoming: &Value) -> Value {
    let Some(existing) = existing else {
        return incoming.clone();
    };
    let (Some(base), Some(next)) = (existing.as_object(), incoming.as_object()) else {
        return incoming.clone();
    };
    let mut merged = base.clone();
    for (key, value) in next {
        let keep_existing = match value {
            Value::Null => true,
            Value::String(text) => text.trim().is_empty(),
            Value::Array(items) => items.is_empty(),
            _ => false,
        };
        if !keep_existing || !merged.contains_key(key) {
            merged.insert(key.clone(), value.clone());
        }
    }
    Value::Object(merged)
}

fn harvest_citations_span(events: &[xgrass_harness::session::SessionEvent]) -> Vec<Value> {
    let mut by_index: BTreeMap<u64, Value> = BTreeMap::new();
    for event in events {
        if event.kind != "tool/result" {
            continue;
        }
        let Some(citations) = event
            .data
            .get("meta")
            .and_then(|meta| meta.get("citations"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        for citation in citations {
            if let Some(index) = citation.get("index").and_then(Value::as_u64) {
                let merged = merge_citation(by_index.get(&index), citation);
                by_index.insert(index, merged);
            }
        }
    }
    by_index.into_values().collect()
}

/// Sources from the current worker execution up to (but not including) a new
/// summary. Used while a live worker is recording its summary, before the
/// summary event is appended to the log.
pub(crate) fn harvest_citations_since_last_summary(
    events: &[xgrass_harness::session::SessionEvent],
) -> Vec<Value> {
    let start = events
        .iter()
        .rposition(|event| event.kind == "subagent/summary")
        .map(|index| index + 1)
        .unwrap_or(0);
    harvest_citations_span(&events[start..])
}

/// Sources for the summary event at `index`: only tool results after the
/// previous summary and up to this summary belong to that delivery. This keeps
/// one resumed execution's numbers from overwriting an earlier delivery.
pub(crate) fn harvest_citations_for_summary_at(
    events: &[xgrass_harness::session::SessionEvent],
    index: usize,
) -> Vec<Value> {
    let Some(summary) = events
        .get(index)
        .filter(|event| event.kind == "subagent/summary")
    else {
        return Vec::new();
    };
    let start = events[..index]
        .iter()
        .rposition(|event| event.kind == "subagent/summary")
        .map(|previous| previous + 1)
        .unwrap_or(0);
    let end = events[..index]
        .iter()
        .rposition(|event| event.seq < summary.seq)
        .map(|position| position + 1)
        .unwrap_or(0);
    if start >= end {
        return Vec::new();
    }
    harvest_citations_span(&events[start..end])
}

/// Sources for the most recent summary event, used by live settlement when the
/// worker report itself did not carry a snapshot.
pub(crate) fn harvest_citations_for_last_summary(
    events: &[xgrass_harness::session::SessionEvent],
) -> Vec<Value> {
    let Some(index) = events
        .iter()
        .rposition(|event| event.kind == "subagent/summary")
    else {
        return harvest_citations(events);
    };
    harvest_citations_for_summary_at(events, index)
}

fn transcript_items(
    events: &[xgrass_harness::session::SessionEvent],
    surface: &[u64],
) -> Vec<TranscriptItem> {
    let mut items: Vec<TranscriptItem> = Vec::new();
    let mut last_assistant: Option<usize> = None;
    let mut last_round_assistant: Option<usize> = None;
    let mut last_assistant_by_turn: HashMap<u64, usize> = HashMap::new();
    let timings = collect_timings(events);
    let failed_attempts = failed_attempt_seqs(events, surface);

    let surface_set: std::collections::HashSet<u64> = surface.iter().copied().collect();
    let first_surface = surface.iter().min().copied();
    // A summary after the last displayed event still belongs to the last page
    // round; the next human prompt starts the following (unpaged) round.
    let page_end = surface
        .iter()
        .max()
        .copied()
        .map(|max_seq| {
            events
                .iter()
                .filter(|event| event.seq > max_seq && is_human_user(event))
                .map(|event| event.seq)
                .min()
                .unwrap_or(u64::MAX)
        })
        .unwrap_or(u64::MAX);
    let summary_in_page = |seq: u64| match first_surface {
        Some(start) => seq >= start && seq < page_end,
        None => true,
    };

    for (event_index, event) in events.iter().enumerate() {
        if is_human_user(event) {
            last_round_assistant = None;
        }
        if event.kind == "subagent/summary" {
            if !summary_in_page(event.seq) {
                continue;
            }
            let Some(summary) = worker_summary_view_at(events, event_index) else {
                continue;
            };
            if let Some(index) = last_round_assistant {
                if let Some(TranscriptItem::Assistant { worker_summary, .. }) = items.get_mut(index)
                {
                    *worker_summary = Some(summary);
                    continue;
                }
            }
            // No assistant row to carry the summary (for example a minimal
            // child log with only a prompt); synthesize a summary-only row so
            // the report is never lost.
            items.push(TranscriptItem::Assistant {
                seq: event.seq,
                text: String::new(),
                thinking: String::new(),
                timestamp: event.time,
                tools: Vec::new(),
                stop_reason: "stop".into(),
                error: None,
                usage: None,
                task_report: None,
                workspace_changes: None,
                worker_summary: Some(summary),
                app_messages: Vec::new(),
                process: None,
                presented: Vec::new(),
            });
            let index = items.len() - 1;
            last_round_assistant = Some(index);
            last_assistant = Some(index);
            continue;
        }
        if event.kind == "assistant/attempt" && failed_attempts.contains(&event.seq) {
            if let Some(item) = transcript_attempt_item(event, &timings) {
                items.push(item);
                let index = items.len() - 1;
                if let Some(turn) = event
                    .data
                    .get("turn")
                    .and_then(Value::as_u64)
                    .filter(|turn| *turn > 0)
                {
                    last_assistant_by_turn.insert(turn, index);
                }
                last_assistant = Some(index);
                last_round_assistant = Some(index);
            }
            continue;
        }
        if !surface_set.contains(&event.seq) {
            continue;
        }
        match event.kind.as_str() {
            "user/message" => {
                let Ok(message) = serde_json::from_value::<Message>(event.data.clone()) else {
                    continue;
                };
                let Message::User {
                    content, source, ..
                } = &message
                else {
                    continue;
                };
                if let Some(item) = compact_item(event.time, content, source) {
                    items.push(item);
                    continue;
                }
                if source.kind != "user" {
                    // Injected notices are context for the model, not human
                    // prompts. Only job notices get a transcript card; the other
                    // notices (plan-mode, skill, …) stay out of the bubbles.
                    if source.kind == "tool-jobs" || source.extra.contains_key("jobId") {
                        if let Some(item) = job_item(content, source, event.time) {
                            items.push(item);
                        }
                    }
                    continue;
                }
                let (text, attachments) = split_attachments(content);
                let mut reminder = parse_reminder(&text);
                if let Some(value) = reminder.as_mut() {
                    // The trigger time is not always inside the persisted text;
                    // the message append time is the best replay fallback.
                    if value.get("occurrenceAt").is_none() {
                        value["occurrenceAt"] = json!(event.time);
                    }
                }
                items.push(TranscriptItem::User {
                    text,
                    timestamp: event.time,
                    attachments,
                    reminder,
                    plan: source
                        .extra
                        .get("plan")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                });
            }
            "assistant/message" => {
                let Some(value) = event.data.get("message") else {
                    continue;
                };
                let Ok(message) = serde_json::from_value::<Message>(value.clone()) else {
                    continue;
                };
                let Message::Assistant { content, .. } = &message else {
                    continue;
                };
                let mut text = String::new();
                let mut thinking = String::new();
                let mut tools = Vec::new();
                for block in content {
                    match block {
                        ContentBlock::Text { text: value } => text.push_str(value),
                        ContentBlock::Reasoning { text: value } => thinking.push_str(value),
                        ContentBlock::ToolCall {
                            id,
                            name,
                            arguments,
                        } => tools.push(ToolItem {
                            id: id.clone(),
                            name: name.clone(),
                            args: serde_json::from_str(arguments).unwrap_or_else(|_| json!({})),
                            content: None,
                            is_error: false,
                            details: None,
                        }),
                        _ => {}
                    }
                }
                let usage = usage_view_from_event(&event.data, &timings);
                let turn = event.data.get("turn").and_then(Value::as_u64).unwrap_or(0);
                let stop_reason = assistant_stop_reason_from_message(&event.data);
                items.push(TranscriptItem::Assistant {
                    seq: event.seq,
                    text,
                    thinking,
                    timestamp: event.time,
                    tools,
                    stop_reason,
                    error: None,
                    usage,
                    task_report: event.data.get("taskReport").cloned(),
                    workspace_changes: event
                        .data
                        .get("workspaceChanges")
                        .filter(|value| !value.is_null())
                        .cloned(),
                    worker_summary: None,
                    app_messages: Vec::new(),
                    process: None,
                    presented: Vec::new(),
                });
                let index = items.len() - 1;
                if turn > 0 {
                    last_assistant_by_turn.insert(turn, index);
                }
                last_assistant = Some(index);
                last_round_assistant = Some(index);
            }
            "tool/result" => {
                let Some(value) = event.data.get("message") else {
                    continue;
                };
                let Ok(message) = serde_json::from_value::<Message>(value.clone()) else {
                    continue;
                };
                let Message::Tool {
                    content,
                    tool_call_id,
                    is_error,
                    ..
                } = &message
                else {
                    continue;
                };
                let text = content
                    .iter()
                    .filter_map(ContentBlock::as_text)
                    .collect::<Vec<_>>()
                    .join("\n");
                if let Some(target) = last_assistant.and_then(|index| match &mut items[index] {
                    TranscriptItem::Assistant { tools, .. } => {
                        tools.iter_mut().find(|tool| tool.id == *tool_call_id)
                    }
                    _ => None,
                }) {
                    target.content = Some(text);
                    target.is_error = *is_error;
                    let mut details = event.data.get("meta").cloned();
                    // Older `todo_write` results carry no meta, but the full
                    // merged checklist is logged right after the result.
                    if details.is_none() {
                        if let Some(next) = events.get(event.seq as usize + 1) {
                            if next.kind == "todo/write" {
                                details = Some(next.data.clone());
                            }
                        }
                    }
                    target.details = details;
                }
            }
            _ => {}
        }
    }

    // App messages are log-only `app/messages` entries appended after the
    // turn. Attach each record to that turn's assistant row (`appMessages`),
    // deduplicating repeated events by message id. A turn that failed before
    // producing a reply still gets a synthetic assistant row for its cards.
    for event in events {
        if event.kind != "app/messages" {
            continue;
        }
        let Some(raw) = event.data.get("messages").and_then(Value::as_array) else {
            continue;
        };
        let mut records: Vec<AppMessageRecord> = Vec::new();
        for value in raw {
            let Ok(record) = serde_json::from_value::<AppMessageRecord>(value.clone()) else {
                continue;
            };
            if record.id.is_empty() || !records.iter().all(|existing| existing.id != record.id) {
                continue;
            }
            records.push(record);
        }
        if records.is_empty() {
            continue;
        }
        let turn = event
            .data
            .get("turn")
            .and_then(Value::as_u64)
            .filter(|turn| *turn > 0);
        let mut target = match turn {
            Some(turn) => last_assistant_by_turn.get(&turn).copied(),
            None => last_assistant,
        };
        if target.is_none() && summary_in_page(event.seq) {
            items.push(TranscriptItem::Assistant {
                seq: event.seq,
                text: String::new(),
                thinking: String::new(),
                timestamp: event.time,
                tools: Vec::new(),
                stop_reason: "stop".into(),
                error: None,
                usage: None,
                task_report: None,
                workspace_changes: None,
                worker_summary: None,
                app_messages: Vec::new(),
                process: None,
                presented: Vec::new(),
            });
            let index = items.len() - 1;
            if let Some(turn) = turn {
                last_assistant_by_turn.insert(turn, index);
            }
            last_assistant = Some(index);
            target = Some(index);
        }
        if let Some(index) = target {
            if let Some(TranscriptItem::Assistant { app_messages, .. }) = items.get_mut(index) {
                for record in records {
                    if app_messages.iter().all(|existing| existing.id != record.id) {
                        app_messages.push(record);
                    }
                }
            }
        }
    }

    // `workspace/changes` is a log-only event appended at turn end; attach the
    // latest summary for each turn to that turn's assistant row. The child
    // transcript preview reads these cards from here.
    for event in events {
        if event.kind != "workspace/changes" {
            continue;
        }
        let Some(turn) = event.data.get("turn").and_then(Value::as_u64) else {
            continue;
        };
        let Some(index) = last_assistant_by_turn.get(&turn).copied() else {
            continue;
        };
        if let Some(TranscriptItem::Assistant {
            workspace_changes, ..
        }) = items.get_mut(index)
        {
            *workspace_changes = Some(event.data.clone());
        }
    }

    // Subagent settlement is a log-only event written after the spawn tool's
    // result. Fold it into that tool's meta so replay shows the same card the
    // live `SubagentSettled` event produced.
    for event in events {
        if event.kind == "subagent/settled" {
            merge_subagent_settled(&mut items, &event.data);
        }
    }

    overlay_turn_stop_reasons(&mut items, events);
    items
}

/// Fold the whole event log into the footer's session totals. Unlike the
/// transcript, this ignores the replay surface: paging and compaction must not
/// change a session-wide reading.
fn session_stats(events: &[xgrass_harness::session::SessionEvent]) -> SessionStatsView {
    let mut stats = SessionStatsView::default();
    let mut turns = std::collections::BTreeSet::new();
    let mut output_by_step = std::collections::BTreeMap::new();
    for event in events {
        match event.kind.as_str() {
            "turn/start" => {
                if let Some(turn) = event.data.get("turn").and_then(Value::as_u64) {
                    turns.insert(turn);
                }
            }
            "step/start" => {
                if let Some(turn) = event.data.get("turn").and_then(Value::as_u64) {
                    turns.insert(turn);
                }
                stats.steps += 1;
            }
            "assistant/message" | "assistant/attempt" => {
                let Some(usage) = event.data.get("usage").and_then(|usage| {
                    serde_json::from_value::<xgrass_harness::llm::TokenUsage>(usage.clone()).ok()
                }) else {
                    continue;
                };
                let billed = usage.billed_output();
                stats.input_tokens += usage.input_tokens;
                stats.cache_read_tokens += usage.cache_read_tokens.unwrap_or(0);
                stats.cache_write_tokens += usage.cache_write_tokens.unwrap_or(0);
                stats.output_tokens += billed;
                stats.pressure_tokens = Some(usage.billed_input());
                if let (Some(turn), Some(step)) = (
                    event.data.get("turn").and_then(Value::as_u64),
                    event.data.get("step").and_then(Value::as_u64),
                ) {
                    output_by_step.insert((turn, step), billed);
                }
            }
            "xgrass/timing" => {
                if let Some(first_token_ms) = event.data.get("firstTokenMs").and_then(Value::as_u64)
                {
                    stats.ttft_ms += first_token_ms;
                    stats.ttft_steps += 1;
                }
                if let Some(duration_ms) = event.data.get("durationMs").and_then(Value::as_u64) {
                    stats.llm_ms += duration_ms;
                }
                if let Some(decode_ms) = event.data.get("decodeMs").and_then(Value::as_u64) {
                    stats.decode_ms += decode_ms;
                    if let (Some(turn), Some(step)) = (
                        event.data.get("turn").and_then(Value::as_u64),
                        event.data.get("step").and_then(Value::as_u64),
                    ) {
                        stats.decode_tokens +=
                            output_by_step.get(&(turn, step)).copied().unwrap_or(0);
                    }
                }
            }
            "request/context" => {
                if let Some(window) = event.data.get("contextWindow").and_then(Value::as_u64) {
                    stats.context_window = Some(window);
                }
                if let Some(tokens) = event.data.get("systemTokens").and_then(Value::as_u64) {
                    stats.system_tokens = Some(tokens);
                }
                if let Some(tokens) = event.data.get("toolsTokens").and_then(Value::as_u64) {
                    stats.tools_tokens = Some(tokens);
                }
                if let Some(tokens) = event.data.get("messageTokens").and_then(Value::as_u64) {
                    stats.message_tokens = Some(tokens);
                }
                if let Some(tokens) = event.data.get("skillsTokens").and_then(Value::as_u64) {
                    stats.skills_tokens = Some(tokens);
                }
                if let Some(tokens) = event.data.get("mcpTokens").and_then(Value::as_u64) {
                    stats.mcp_tokens = Some(tokens);
                }
                if let Some(tokens) = event.data.get("subagentTokens").and_then(Value::as_u64) {
                    stats.subagent_tokens = Some(tokens);
                }
            }
            _ => {}
        }
    }
    stats.turns = turns.len() as u64;
    stats
}

fn merge_subagent_settled(items: &mut [TranscriptItem], data: &Value) {
    let Some(name) = data.get("name").and_then(Value::as_str) else {
        return;
    };
    for item in items.iter_mut() {
        let TranscriptItem::Assistant { tools, .. } = item else {
            continue;
        };
        for tool in tools.iter_mut() {
            let Some(details) = tool.details.as_mut() else {
                continue;
            };
            let task_id = data.get("taskId").and_then(Value::as_i64);
            let reason = data.get("reason").and_then(Value::as_str);
            let status = match reason {
                Some("completed") => "completed",
                Some("interrupted") => "interrupted",
                Some("error" | "aborted") => "failed",
                _ => data
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("sleeping"),
            };
            let apply = |card: &mut Value| {
                let same_task = task_id
                    .zip(card.get("taskId").and_then(Value::as_i64))
                    .is_some_and(|(left, right)| left == right);
                if same_task {
                    card["status"] = json!(status);
                }
            };
            if let Some(card) = details.get_mut("taskCard") {
                apply(card);
            }
            if let Some(list) = details.get_mut("taskCards").and_then(Value::as_array_mut) {
                for card in list {
                    apply(card);
                }
            }
            let Some(subagent) = details.get_mut("subagent") else {
                continue;
            };
            if subagent.get("name").and_then(Value::as_str) != Some(name) {
                continue;
            }
            if let Some(child_id) = data.get("childId").and_then(Value::as_str) {
                subagent["childId"] = json!(child_id);
            }
            if let Some(status) = data.get("status").and_then(Value::as_str) {
                subagent["status"] = json!(status);
            }
            if let Some(reason) = data.get("reason").and_then(Value::as_str) {
                subagent["reason"] = json!(reason);
            }
            if let Some(text) = data
                .get("text")
                .and_then(Value::as_str)
                .filter(|text| !text.trim().is_empty())
            {
                subagent["text"] = json!(text);
            }
            if let Some(list) = data.get("tools").and_then(Value::as_array) {
                let merged: Vec<Value> = list.iter().filter_map(subagent_tool).collect();
                subagent["tools"] = Value::Array(merged);
            }
        }
    }
}

fn subagent_tool(value: &Value) -> Option<Value> {
    match value {
        Value::String(name) => Some(json!({ "name": name, "done": true })),
        Value::Object(object) => {
            let name = object.get("name").and_then(Value::as_str)?;
            Some(json!({
                "name": name,
                "done": object.get("done").and_then(Value::as_bool).unwrap_or(true),
            }))
        }
        _ => None,
    }
}

pub(crate) fn split_attachments(content: &[ContentBlock]) -> (String, Vec<AttachmentRef>) {
    let mut text = String::new();
    let mut attachments = Vec::new();
    for block in content {
        match block {
            ContentBlock::Text { text: value } => {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(value);
            }
            ContentBlock::Image { attachment, .. } => {
                attachments.push(attachment_ref(attachment));
            }
            ContentBlock::File { attachment } => {
                attachments.push(attachment_ref(attachment));
            }
            _ => {}
        }
    }
    (strip_attachments_listing(&text), attachments)
}

/// Drop the `[attachments]` path listing that older and current user messages
/// carry for the model. The transcript shows file chips instead, sourced from
/// the File/Image blocks, so the paths must not leak into the bubble.
fn strip_attachments_listing(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let Some(index) = lines.iter().position(|line| line.trim() == "[attachments]") else {
        return text.to_string();
    };
    let listing = lines[index + 1..].iter().all(|line| {
        let line = line.trim();
        line.is_empty() || (line.starts_with("- ") && line.contains(" -> "))
    });
    if !listing {
        return text.to_string();
    }
    lines[..index].join("\n").trim_end().to_string()
}

struct ParsedJob {
    job_id: String,
    kind: Option<String>,
    status: String,
    output: Option<String>,
}

/// Recover a job card from the injected notice body when the persisted source
/// has no structured fields (sessions written before they were stamped).
fn parse_job_notice(text: &str) -> Option<ParsedJob> {
    let rest = text.trim_start().strip_prefix("background job ")?;
    let (job_id, rest) = rest.split_once(' ')?;
    let job_id = job_id.trim();
    if job_id.is_empty() {
        return None;
    }
    let (kind, rest) = if let Some(after) = rest.trim_start().strip_prefix('(') {
        let (kind, after) = after.split_once(')')?;
        (Some(kind.trim().to_string()), after)
    } else {
        (None, rest)
    };
    let rest = rest.trim_start().strip_prefix("finished ")?;
    let status_end = rest
        .find(|c: char| !c.is_ascii_lowercase() && c != '_')
        .unwrap_or(rest.len());
    let status = rest[..status_end].trim();
    if status.is_empty() {
        return None;
    }
    let tail = rest[status_end..]
        .trim_start_matches(|c: char| c == '.' || c == ' ')
        .trim_start();
    let output = tail.strip_prefix("Output:").map(|value| {
        value
            .trim_start_matches(|c: char| c == ' ' || c == '\n' || c == '\r')
            .to_string()
    });
    Some(ParsedJob {
        job_id: job_id.to_string(),
        kind,
        status: status.to_string(),
        output,
    })
}

fn job_item(
    content: &[ContentBlock],
    source: &xgrass_harness::llm::MessageSource,
    timestamp: i64,
) -> Option<TranscriptItem> {
    let text = content
        .iter()
        .filter_map(ContentBlock::as_text)
        .collect::<Vec<_>>()
        .join("\n");
    let parsed = parse_job_notice(&text);
    let extra = &source.extra;
    let field = |key: &str| extra.get(key).and_then(Value::as_str);
    let job_id = field("jobId")
        .map(str::to_string)
        .or_else(|| parsed.as_ref().map(|job| job.job_id.clone()))?;
    let job_kind = field("jobKind")
        .map(str::to_string)
        .or_else(|| parsed.as_ref().and_then(|job| job.kind.clone()))
        .unwrap_or_default();
    let label = field("label").unwrap_or("").to_string();
    let status = field("status")
        .map(str::to_string)
        .or_else(|| parsed.as_ref().map(|job| job.status.clone()))
        .unwrap_or_default();
    let output = field("output")
        .map(str::to_string)
        .or_else(|| parsed.as_ref().and_then(|job| job.output.clone()));
    Some(TranscriptItem::Job {
        job_id,
        job_kind,
        label,
        status,
        output,
        timestamp,
    })
}

fn attachment_ref(attachment: &xgrass_harness::llm::AttachmentRef) -> AttachmentRef {
    let path = attachment
        .path
        .clone()
        .unwrap_or_else(|| attachment.id.clone());
    let name = attachment
        .extra
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            std::path::Path::new(&path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| attachment.id.clone())
        });
    AttachmentRef {
        name,
        path,
        size: attachment.bytes,
    }
}

/// Read the body of the first `<tag>…</tag>` pair.
fn tag_content<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(&text[start..end])
}

/// Remove the first `<tag>…</tag>` pair from `text`.
fn strip_tag(text: &str, tag: &str) -> String {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let Some(start) = text.find(&open) else {
        return text.to_string();
    };
    let Some(relative_end) = text[start + open.len()..].find(&close) else {
        return text.to_string();
    };
    let end = start + open.len() + relative_end + close.len();
    format!("{}{}", &text[..start], &text[end..])
}

/// Recognise both the current `<schedule-reminder>` block and the legacy
/// `[SCHEDULE REMINDER]` + `<title>` text. Returns the fields the transcript
/// reminder row and `ReminderRef` consume.
fn parse_reminder(text: &str) -> Option<Value> {
    let body = if let Some(start) = text.find("<schedule-reminder>") {
        let content_start = start + "<schedule-reminder>".len();
        let end = text[content_start..].find("</schedule-reminder>")? + content_start;
        &text[content_start..end]
    } else if let Some(marker) = text.find("[SCHEDULE REMINDER]") {
        &text[marker + "[SCHEDULE REMINDER]".len()..]
    } else {
        return None;
    };

    let title = tag_content(body, "title")?.trim().to_string();
    if title.is_empty() {
        return None;
    }
    let schedule_id = tag_content(body, "schedule-id")
        .or_else(|| tag_content(body, "id"))
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let occurrence = tag_content(body, "occurrence-at")
        .map(str::trim)
        .filter(|value| !value.is_empty());

    let mut prompt = strip_tag(body, "title");
    prompt = strip_tag(&prompt, "schedule-id");
    prompt = strip_tag(&prompt, "occurrence-at");
    prompt = strip_tag(&prompt, "id");
    let prompt = prompt.trim().to_string();

    let mut reminder = json!({ "title": title, "prompt": prompt });
    if let Some(id) = schedule_id {
        reminder["scheduleId"] = json!(id);
    }
    if let Some(occurrence) = occurrence {
        reminder["occurrenceAt"] = match occurrence.parse::<i64>() {
            Ok(value) => json!(value),
            Err(_) => json!(occurrence),
        };
    }
    Some(reminder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use xgrass_harness::session::SessionEvent;

    fn event(seq: u64, kind: &str, data: Value) -> SessionEvent {
        SessionEvent {
            kind: kind.into(),
            seq,
            time: 1_000 + seq as i64,
            data,
            ignorable: None,
            surface_op: None,
            source_event_seqs: None,
        }
    }

    fn checkpoint_event(seq: u64, start: u64, end: u64, count: usize) -> SessionEvent {
        let mut source = xgrass_harness::llm::MessageSource::kind("compact-checkpoint");
        source.extra.insert("compactedCount".into(), json!(count));
        let message = Message::injected(source, vec![ContentBlock::text("summary")]);
        SessionEvent {
            kind: "user/message".into(),
            seq,
            time: 1_000 + seq as i64,
            data: serde_json::to_value(message).unwrap(),
            ignorable: None,
            surface_op: Some(json!({
                "op": "replace",
                "startSeq": start,
                "endSeq": end,
            })),
            source_event_seqs: None,
        }
    }

    fn tool_call(id: &str, name: &str, arguments: Value) -> ContentBlock {
        ContentBlock::ToolCall {
            id: id.into(),
            name: name.into(),
            arguments: serde_json::to_string(&arguments).unwrap(),
        }
    }

    #[test]
    fn reminders_are_extracted_from_both_formats() {
        let current = parse_reminder(
            "[SCHEDULE REMINDER]\n<schedule-reminder>\n<title>Standup</title>\n\
             <schedule-id>s1</schedule-id>\n<occurrence-at>1700000000000</occurrence-at>\n\
             check in\n</schedule-reminder>",
        )
        .unwrap();
        assert_eq!(current["title"], "Standup");
        assert_eq!(current["scheduleId"], "s1");
        assert_eq!(current["prompt"], "check in");
        assert_eq!(current["occurrenceAt"], 1_700_000_000_000i64);

        let legacy = parse_reminder("[SCHEDULE REMINDER]\n<title>喝水</title>\n该喝水了").unwrap();
        assert_eq!(legacy["title"], "喝水");
        assert_eq!(legacy["prompt"], "该喝水了");
        assert!(legacy.get("scheduleId").is_none());
    }

    #[test]
    fn build_restores_schedule_todo_and_subagent_meta() {
        let schedule = json!({
            "id": "s1",
            "title": "喝水",
            "prompt": "多喝水",
            "rrule": "",
            "target": "this_session",
            "frequency": "每天",
            "timeZone": "UTC",
            "createdAt": 1,
            "updatedAt": 1,
            "nextAt": null,
            "lastFiredAt": null,
            "lastOccurrenceAt": null,
        });
        let todos = json!([
            { "id": "a", "content": "one", "status": "completed" },
            { "id": "b", "content": "two", "status": "in_progress" }
        ]);
        let subagent = json!({
            "name": "agent-1",
            "status": "running",
            "text": "",
            "tools": [],
        });
        let calls = vec![
            tool_call("c1", "schedule_create", json!({ "title": "喝水" })),
            tool_call("c2", "todo_write", json!({ "merge": true })),
            tool_call("c3", "subagent", json!({ "name": "agent-1" })),
        ];
        let events = vec![
            event(
                0,
                "assistant/message",
                json!({
                    "turn": 1,
                    "step": 1,
                    "stopReason": "tool",
                    "message": Message::assistant(calls, "p", "m"),
                }),
            ),
            event(
                1,
                "tool/result",
                json!({
                    "message": Message::tool_result("c1", vec![ContentBlock::text("ok")], false),
                    "meta": { "schedule": schedule },
                }),
            ),
            event(
                2,
                "tool/result",
                json!({
                    "message": Message::tool_result("c2", vec![ContentBlock::text("ok")], false),
                    "meta": { "todos": todos },
                }),
            ),
            event(
                3,
                "tool/result",
                json!({
                    "message": Message::tool_result("c3", vec![ContentBlock::text("ok")], false),
                    "meta": {
                        "subagent": subagent,
                        "taskCard": {
                            "taskId": 12,
                            "subAgentId": 3,
                            "subAgentName": "agent-1",
                            "classId": 2,
                            "className": "worker",
                            "task": "do work",
                            "status": "running",
                        },
                    },
                }),
            ),
            event(
                4,
                "subagent/settled",
                json!({
                    "name": "agent-1",
                    "taskId": 12,
                    "status": "inactive",
                    "reason": "completed",
                    "text": "done",
                    "tools": ["read", "grep"],
                }),
            ),
        ];
        let built = build(&events, &[0, 1, 2, 3], &[]);
        let tools = &built["messages"][0]["tools"];
        assert_eq!(tools[0]["details"]["schedule"]["id"], "s1");
        assert_eq!(tools[1]["details"]["todos"][1]["content"], "two");
        assert_eq!(tools[2]["details"]["subagent"]["status"], "inactive");
        assert_eq!(tools[2]["details"]["subagent"]["reason"], "completed");
        assert_eq!(tools[2]["details"]["subagent"]["text"], "done");
        assert_eq!(tools[2]["details"]["subagent"]["tools"][0]["name"], "read");
        assert_eq!(tools[2]["details"]["subagent"]["tools"][0]["done"], true);
        assert_eq!(tools[2]["details"]["taskCard"]["status"], "completed");
    }

    #[test]
    fn history_overlays_db_task_statuses_onto_dispatch_cards() {
        let events = vec![
            event(
                0,
                "assistant/message",
                json!({
                    "stopReason": "tool",
                    "message": Message::assistant(
                        vec![tool_call("c1", "dispatch_task", json!({}))],
                        "lead",
                        "model",
                    ),
                }),
            ),
            event(
                1,
                "tool/result",
                json!({
                    "message": Message::tool_result(
                        "c1",
                        vec![ContentBlock::text("queued")],
                        false,
                    ),
                    "meta": {
                        "taskCard": {
                            "taskId": 12,
                            "subAgentName": "agent-1",
                            "task": "do work",
                            "status": "running",
                        },
                        "taskCards": [
                            {
                                "taskId": 12,
                                "subAgentName": "agent-1",
                                "task": "do work",
                                "status": "running",
                            },
                            {
                                "taskId": 13,
                                "subAgentName": "agent-2",
                                "task": "other work",
                                "status": "running",
                            },
                        ],
                    },
                }),
            ),
            event(
                2,
                "assistant/message",
                json!({
                    "stopReason": "stop",
                    "message": Message::assistant(
                        vec![ContentBlock::text("report")],
                        "lead",
                        "model",
                    ),
                    "taskReport": {
                        "taskId": 12,
                        "subAgentName": "agent-1",
                        "task": "do work",
                        "status": "running",
                        "summary": "partial",
                    },
                }),
            ),
        ];
        let mut built = build(&events, &[0, 1, 2], &[]);
        let mut statuses = HashMap::new();
        statuses.insert(12, "interrupted".to_string());
        statuses.insert(13, "completed".to_string());
        overlay_task_statuses(&mut built, &statuses);
        let details = &built["messages"][0]["tools"][0]["details"];
        assert_eq!(details["taskCard"]["status"], "interrupted");
        assert_eq!(details["taskCards"][0]["status"], "interrupted");
        assert_eq!(details["taskCards"][1]["status"], "completed");
        assert_eq!(built["messages"][1]["taskReport"]["status"], "interrupted");
    }

    #[test]
    fn a_persisted_worker_report_replays_as_a_reply_with_file_cards() {
        let events = vec![
            event(
                0,
                "assistant/message",
                json!({
                    "stopReason": "stop",
                    "taskReport": {
                        "taskId": 7,
                        "subAgentName": "agent-1",
                        "task": "写夜班安排",
                        "status": "completed",
                        "title": "夜班结果",
                        "summary": "## 夜班结果\n\n全部完成。"
                    },
                    "message": Message::assistant(
                        vec![
                            ContentBlock::text("## 夜班结果\n\n全部完成。"),
                            tool_call(
                                "c9",
                                "present",
                                json!({ "files": [{ "path": "/tmp/夜班.md" }] }),
                            ),
                        ],
                        "subagent",
                        "report",
                    ),
                }),
            ),
            event(
                1,
                "tool/result",
                json!({
                    "message": Message::tool_result(
                        "c9",
                        vec![ContentBlock::text("Presented /tmp/夜班.md")],
                        false,
                    ),
                    "meta": {
                        "files": [{
                            "path": "/tmp/夜班.md",
                            "description": "夜班安排"
                        }]
                    },
                }),
            ),
        ];
        let built = build(&events, &[0, 1], &[]);
        let item = &built["messages"][0];
        assert_eq!(item["text"], "## 夜班结果\n\n全部完成。");
        assert_eq!(item["taskReport"]["taskId"], 7);
        assert_eq!(item["taskReport"]["title"], "夜班结果");
        assert_eq!(item["tools"][0]["name"], "present");
        assert_eq!(
            item["tools"][0]["details"]["files"][0]["path"],
            "/tmp/夜班.md"
        );
    }

    #[test]
    fn a_persisted_worker_report_keeps_its_child_usage_and_duration() {
        let events = vec![event(
            0,
            "assistant/message",
            json!({
                "stopReason": "stop",
                "taskUsage": {
                    "input_tokens": 12,
                    "cache_read_tokens": 3,
                    "output_tokens": 4,
                    "total_tokens": 19,
                    "provider": "p",
                    "model": "m",
                    "duration_ms": 3_200
                },
                "taskReport": {
                    "taskId": 7,
                    "subAgentName": "agent-1",
                    "task": "写夜班安排",
                    "status": "completed",
                    "title": "夜班结果",
                    "summary": "完成"
                },
                "message": Message::assistant(
                    vec![ContentBlock::text("完成")],
                    "subagent",
                    "report",
                ),
            }),
        )];
        let built = build(&events, &[0], &[]);
        let usage = &built["messages"][0]["usage"];
        assert_eq!(usage["inputTokens"], 12);
        assert_eq!(usage["cacheReadTokens"], 3);
        assert_eq!(usage["outputTokens"], 4);
        assert_eq!(usage["totalTokens"], 19);
        assert_eq!(usage["provider"], "p");
        assert_eq!(usage["model"], "m");
        assert_eq!(usage["durationMs"], 3_200);
        let (outline, _) = build_task_preview(&events);
        let outline_usage = &outline[0]["usage"];
        assert_eq!(outline_usage["provider"], "p");
        assert_eq!(outline_usage["model"], "m");
        assert_eq!(outline_usage["durationMs"], 3_200);
        assert_eq!(outline_usage["inputTokens"], 12);
        assert_eq!(outline_usage["outputTokens"], 4);
    }

    #[test]
    fn task_preview_outline_keeps_route_and_timing_on_usage() {
        let events = vec![
            event(
                0,
                "user/message",
                serde_json::to_value(Message::user("go")).unwrap(),
            ),
            event(
                1,
                "assistant/message",
                json!({
                    "turn": 1,
                    "step": 1,
                    "stopReason": "stop",
                    "message": Message::assistant(
                        vec![ContentBlock::text("done")],
                        "deepseek",
                        "deepseek-chat",
                    ),
                    "usage": {
                        "inputTokens": 12,
                        "outputTokens": 4,
                        "cacheReadTokens": 3
                    },
                }),
            ),
            event(
                2,
                "xgrass/timing",
                json!({
                    "turn": 1,
                    "step": 1,
                    "provider": "deepseek",
                    "model": "deepseek-chat",
                    "firstTokenMs": 198,
                    "decodeMs": 1200,
                    "durationMs": 3230
                }),
            ),
        ];
        let (outline, _) = build_task_preview(&events);
        let usage = &outline[1]["usage"];
        assert_eq!(usage["inputTokens"], 12);
        assert_eq!(usage["cacheReadTokens"], 3);
        assert_eq!(usage["outputTokens"], 4);
        assert_eq!(usage["provider"], "deepseek");
        assert_eq!(usage["model"], "deepseek-chat");
        assert_eq!(usage["firstTokenMs"], 198);
        assert_eq!(usage["decodeMs"], 1200);
        assert_eq!(usage["durationMs"], 3230);
        let built = build(&events, &[1], &[]);
        assert_eq!(built["messages"][0]["usage"]["durationMs"], 3230);
        assert_eq!(built["messages"][0]["usage"]["provider"], "deepseek");
    }

    #[test]
    fn history_rebuilds_changed_files_for_report_rows_and_child_turns() {
        let changes = json!({
            "turn": 1,
            "cwd": "/work/tasks/1",
            "files": [{
                "path": "tank.html",
                "display": "tank.html",
                "added": 503,
                "deleted": 0,
                "diff": {
                    "kind": "text",
                    "before": false,
                    "after": true,
                    "hunks": [{
                        "oldStart": 1,
                        "oldLines": 0,
                        "newStart": 1,
                        "newLines": 1,
                        "lines": ["+<h1>tank</h1>"]
                    }]
                }
            }],
            "total": 1,
            "added": 503,
            "deleted": 0
        });
        // Parent report row: persisted workspaceChanges on assistant/message.
        let parent = vec![event(
            0,
            "assistant/message",
            json!({
                "stopReason": "stop",
                "message": Message::assistant(vec![ContentBlock::text("done")], "subagent", "report"),
                "workspaceChanges": changes.clone(),
            }),
        )];
        let built = build(&parent, &[0], &[]);
        assert_eq!(
            built["messages"][0]["workspaceChanges"]["files"][0]["path"],
            "tank.html"
        );
        assert_eq!(built["messages"][0]["workspaceChanges"]["added"], 503);

        // Child transcript: log-only workspace/changes attaches to its turn.
        let child = vec![
            event(
                0,
                "user/message",
                serde_json::to_value(Message::user("build")).unwrap(),
            ),
            event(
                1,
                "assistant/message",
                json!({
                    "turn": 1,
                    "step": 1,
                    "stopReason": "stop",
                    "message": Message::assistant(vec![ContentBlock::text("built")], "p", "m"),
                }),
            ),
            event(2, "workspace/changes", changes),
        ];
        let built = build(&child, &[0, 1], &[]);
        assert_eq!(
            built["messages"][1]["workspaceChanges"]["files"][0]["display"],
            "tank.html"
        );
        assert_eq!(
            built["messages"][1]["workspaceChanges"]["files"][0]["added"],
            503
        );
    }

    #[test]
    fn manual_preview_keeps_each_rounds_sources_and_changes() {
        let user = |seq| {
            event(
                seq,
                "user/message",
                serde_json::to_value(Message::user("q")).unwrap(),
            )
        };
        let reply = |seq, turn: u64| {
            event(
                seq,
                "assistant/message",
                json!({
                    "turn": turn,
                    "message": Message::assistant(vec![ContentBlock::text("a [1]")], "p", "m"),
                }),
            )
        };
        let mut events = vec![
            user(0),
            event(
                1,
                "tool/result",
                json!({ "meta": { "citations": [{ "index": 1, "kind": "web", "url": "https://a.test" }] } }),
            ),
            reply(2, 1),
            event(3, "workspace/changes", json!({ "turn": 1, "files": [] })),
            user(4),
            reply(5, 2),
            event(
                6,
                "subagent/summary",
                json!({ "title": "T", "summary": "S", "files": [] }),
            ),
        ];
        let (mut messages, mut summary) = build_task_preview(&events);
        adapt_manual_preview(&events, &mut messages, &mut summary);
        assert_eq!(messages[1]["citations"][0]["url"], "https://a.test");
        assert_eq!(messages[1]["workspaceChanges"]["turn"], 1);
        assert!(messages[3].get("citations").is_none());
        assert!(messages[3]["workerSummary"].get("citations").is_none());
        assert_eq!(summary["summary"], "S");

        for turn in 0..=HISTORY_PAGE as u64 {
            let seq = events.len() as u64;
            events.push(user(seq));
            events.push(reply(seq + 1, turn + 3));
        }
        let (mut messages, mut summary) = build_task_preview(&events);
        assert!(!summary.is_null());
        adapt_manual_preview(&events, &mut messages, &mut summary);
        assert!(summary.is_null());
    }

    #[test]
    fn legacy_todo_write_log_restores_the_full_list() {
        let todos = json!([
            { "id": "a", "content": "one", "status": "completed" },
            { "id": "b", "content": "two", "status": "pending" }
        ]);
        let events = vec![
            event(
                0,
                "assistant/message",
                json!({
                    "turn": 1,
                    "step": 1,
                    "stopReason": "tool",
                    "message": Message::assistant(
                        vec![tool_call("c1", "todo_write", json!({ "merge": true }))],
                        "p",
                        "m",
                    ),
                }),
            ),
            event(
                1,
                "tool/result",
                json!({
                    "message": Message::tool_result("c1", vec![ContentBlock::text("ok")], false),
                }),
            ),
            event(2, "todo/write", json!({ "todos": todos })),
        ];
        let built = build(&events, &[0, 1], &[]);
        assert_eq!(
            built["messages"][0]["tools"][0]["details"]["todos"][1]["id"],
            "b"
        );
    }

    #[test]
    fn attachment_paths_are_hidden_but_chips_survive() {
        let attachment = xgrass_harness::llm::AttachmentRef {
            id: "a1".into(),
            media_type: Some("application/pdf".into()),
            bytes: Some(9),
            path: Some("C:\\tmp\\report.pdf".into()),
            width: None,
            height: None,
            data: None,
            extra: [("name".to_string(), json!("report.pdf"))]
                .into_iter()
                .collect(),
        };
        let message = Message::injected(
            xgrass_harness::llm::MessageSource::user(),
            vec![
                ContentBlock::text("看看这个\n[attachments]\n- report.pdf -> C:\\tmp\\report.pdf"),
                ContentBlock::File { attachment },
            ],
        );
        let events = vec![event(
            0,
            "user/message",
            serde_json::to_value(message).unwrap(),
        )];
        let built = build(&events, &[0], &[]);
        let user = &built["messages"][0];
        assert_eq!(user["text"], "看看这个");
        assert_eq!(user["attachments"][0]["name"], "report.pdf");
        assert_eq!(user["attachments"][0]["path"], "C:\\tmp\\report.pdf");
    }

    #[test]
    fn a_user_authored_attachments_heading_is_preserved() {
        let built = build(
            &[event(
                0,
                "user/message",
                serde_json::to_value(Message::user("[attachments]\nkeep this")).unwrap(),
            )],
            &[0],
            &[],
        );
        assert_eq!(built["messages"][0]["text"], "[attachments]\nkeep this");
    }

    #[test]
    fn a_plan_message_keeps_its_plan_flag() {
        let mut source = xgrass_harness::llm::MessageSource::user();
        source.extra.insert("plan".to_string(), json!(true));
        let built = build(
            &[event(
                0,
                "user/message",
                serde_json::to_value(Message::injected(
                    source,
                    vec![ContentBlock::text("整理发布步骤")],
                ))
                .unwrap(),
            )],
            &[0],
            &[],
        );
        let user = &built["messages"][0];
        assert_eq!(user["plan"], true);
        assert_eq!(user["text"], "整理发布步骤");
    }

    #[test]
    fn a_compact_checkpoint_replays_as_a_folded_row() {
        let mut source = xgrass_harness::llm::MessageSource::kind("compact-checkpoint");
        source.extra.insert("compactedCount".into(), json!(7));
        let message = Message::injected(
            source,
            xgrass_harness::compaction::summarizer::frame_summary("earlier work"),
        );
        let built = build(
            &[event(
                0,
                "user/message",
                serde_json::to_value(message).unwrap(),
            )],
            &[0],
            &[],
        );
        let item = &built["messages"][0];
        assert_eq!(item["role"], "compact");
        assert_eq!(item["count"], 7);
        assert_eq!(item["summary"], "earlier work");
        assert_eq!(item["timestamp"], 1_000i64);
    }

    #[test]
    fn citation_harvest_lets_later_rounds_win_by_index() {
        let events = vec![
            event(
                0,
                "tool/result",
                json!({
                    "meta": {
                        "citations": [
                            { "index": 1, "kind": "web", "url": "https://old.test", "title": "Old" },
                            { "index": 2, "kind": "web", "url": "https://keep.test" }
                        ]
                    }
                }),
            ),
            event(
                1,
                "tool/result",
                json!({
                    "meta": {
                        "citations": [
                            { "index": 1, "kind": "web", "url": "https://new.test", "title": "New" }
                        ]
                    }
                }),
            ),
        ];
        let citations = harvest_citations(&events);
        assert_eq!(citations.len(), 2);
        assert_eq!(citations[0]["url"], "https://new.test");
        assert_eq!(citations[0]["title"], "New");
        assert_eq!(citations[1]["index"], 2);
    }

    #[test]
    fn delivery_citation_spans_survive_resume_and_fill_metadata_within_one_run() {
        let events = vec![
            event(
                0,
                "user/message",
                serde_json::to_value(Message::user("first batch")).unwrap(),
            ),
            event(
                1,
                "tool/result",
                json!({
                    "meta": {
                        "citations": [
                            { "index": 1, "kind": "web", "url": "https://old.test/1", "title": "" },
                            { "index": 2, "kind": "web", "url": "https://old.test/2" },
                            { "index": 3, "kind": "kb", "docId": "doc-1", "pageNo": 2 },
                            { "index": 4, "kind": "kb", "docId": "doc-1", "pageNo": 3 }
                        ]
                    }
                }),
            ),
            event(
                2,
                "tool/result",
                json!({
                    "meta": {
                        "citations": [
                            { "index": 1, "kind": "web", "url": "https://old.test/1", "title": "Filled", "snippet": "meta" },
                            { "index": 2, "kind": "web", "url": "https://old.test/2", "snippet": "second" }
                        ]
                    }
                }),
            ),
            event(
                3,
                "assistant/message",
                json!({
                    "turn": 1,
                    "message": Message::assistant(vec![ContentBlock::text("old answer")], "p", "m"),
                }),
            ),
            event(
                4,
                "subagent/summary",
                json!({
                    "title": "First",
                    "summary": "First done [1].",
                    "files": [],
                }),
            ),
            event(
                5,
                "user/message",
                serde_json::to_value(Message::user("resume")).unwrap(),
            ),
            event(
                6,
                "tool/result",
                json!({
                    "meta": {
                        "citations": [
                            { "index": 1, "kind": "web", "url": "https://new.test/1", "title": "Newest" }
                        ]
                    }
                }),
            ),
            event(
                7,
                "assistant/message",
                json!({
                    "turn": 2,
                    "message": Message::assistant(vec![ContentBlock::text("new answer")], "p", "m"),
                }),
            ),
            event(
                8,
                "subagent/summary",
                json!({
                    "title": "Second",
                    "summary": "Second done [1].",
                    "files": [],
                }),
            ),
        ];
        let first = harvest_citations_for_summary_at(&events, 4);
        assert_eq!(first.len(), 4);
        assert_eq!(first[0]["url"], "https://old.test/1");
        assert_eq!(first[0]["title"], "Filled");
        assert_eq!(first[0]["snippet"], "meta");
        let second = harvest_citations_for_summary_at(&events, 8);
        assert_eq!(second.len(), 1);
        assert_eq!(second[0]["url"], "https://new.test/1");

        for (messages, summary) in [
            build_task_preview(&events),
            build_task_preview_full(&events),
        ] {
            let messages = messages.as_array().unwrap();
            let first_summary = messages
                .iter()
                .find(|item| item["workerSummary"]["title"] == "First")
                .expect("first summary row");
            assert_eq!(
                first_summary["workerSummary"]["citations"]
                    .as_array()
                    .unwrap()
                    .len(),
                4
            );
            let second_summary = messages
                .iter()
                .find(|item| item["workerSummary"]["title"] == "Second")
                .expect("second summary row");
            let citations = second_summary["workerSummary"]["citations"]
                .as_array()
                .unwrap();
            assert_eq!(citations.len(), 1);
            assert_eq!(citations[0]["url"], "https://new.test/1");
            assert_eq!(summary["title"], "Second");
            assert_eq!(summary["citations"][0]["url"], "https://new.test/1");
        }
    }

    #[test]
    fn persisted_summary_snapshot_wins_over_later_tool_results() {
        let explicit = json!([
            { "index": 1, "kind": "web", "url": "https://explicit.test/1" }
        ]);
        let events = vec![
            event(
                0,
                "user/message",
                serde_json::to_value(Message::user("first batch")).unwrap(),
            ),
            event(
                1,
                "tool/result",
                json!({
                    "meta": {
                        "citations": [
                            { "index": 1, "kind": "web", "url": "https://first.test/1" },
                            { "index": 2, "kind": "web", "url": "https://first.test/2" }
                        ]
                    }
                }),
            ),
            event(
                2,
                "assistant/message",
                json!({
                    "turn": 1,
                    "message": Message::assistant(vec![ContentBlock::text("stored answer")], "p", "m"),
                }),
            ),
            event(
                3,
                "subagent/summary",
                json!({
                    "title": "Stored",
                    "summary": "Stored done [1].",
                    "files": [],
                    "citations": explicit,
                }),
            ),
        ];
        let (messages, summary) = build_task_preview(&events);
        let row = messages
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["workerSummary"]["title"] == "Stored")
            .expect("stored summary row");
        assert_eq!(
            row["workerSummary"]["citations"][0]["url"],
            "https://explicit.test/1"
        );
        assert_eq!(
            row["workerSummary"]["citations"].as_array().unwrap().len(),
            1
        );
        assert_eq!(summary["citations"][0]["url"], "https://explicit.test/1");
    }

    #[test]
    fn aborted_turn_keeps_stop_reason_after_replay() {
        let events = vec![
            event(0, "turn/start", json!({ "turn": 1 })),
            event(
                1,
                "user/message",
                serde_json::to_value(Message::user("stop this")).unwrap(),
            ),
            event(
                2,
                "assistant/message",
                json!({
                    "turn": 1,
                    "step": 1,
                    "interrupted": true,
                    "message": Message::assistant(
                        vec![ContentBlock::text("partial")],
                        "p",
                        "m",
                    ),
                }),
            ),
            event(
                3,
                "turn/end",
                json!({
                    "turn": 1,
                    "reason": { "kind": "aborted", "reason": { "kind": "user" } },
                }),
            ),
        ];
        let built = build(&events, &[1, 2], &[]);
        assert_eq!(built["messages"][1]["stopReason"], "aborted");
        let (outline, _) = build_task_preview(&events);
        assert_eq!(outline[1]["stopReason"], "aborted");
    }

    #[test]
    fn open_turn_without_end_is_interrupted_not_completed() {
        let events = vec![
            event(0, "turn/start", json!({ "turn": 1 })),
            event(
                1,
                "user/message",
                serde_json::to_value(Message::user("keep going")).unwrap(),
            ),
            event(
                2,
                "assistant/message",
                json!({
                    "turn": 1,
                    "message": Message::assistant(vec![ContentBlock::text("mid")], "p", "m"),
                }),
            ),
        ];
        let built = build(&events, &[1, 2], &[]);
        assert_eq!(built["messages"][1]["stopReason"], "interrupted");
        let (outline, _) = build_task_preview(&events);
        assert_eq!(outline[1]["stopReason"], "interrupted");
    }

    /// Append one human round: prompt, assistant with a tool call, and the
    /// tool result. `seq` stays dense so `events.get(seq)` replay indexing works.
    fn push_round(events: &mut Vec<SessionEvent>, index: usize) {
        let seq = events.len() as u64;
        events.push(event(
            seq,
            "user/message",
            serde_json::to_value(Message::user(format!("prompt {index}"))).unwrap(),
        ));
        let seq = events.len() as u64;
        let call_id = format!("c{index}");
        events.push(event(
            seq,
            "assistant/message",
            json!({
                "message": Message::assistant(
                    vec![
                        ContentBlock::text(format!("reply {index}")),
                        tool_call(&call_id, "read", json!({ "path": format!("{index}.txt") })),
                    ],
                    "p",
                    "m",
                ),
                "stopReason": "tool",
            }),
        ));
        let seq = events.len() as u64;
        events.push(event(
            seq,
            "tool/result",
            json!({
                "message": Message::tool_result(
                    &call_id,
                    vec![ContentBlock::text(format!("result {index}"))],
                    false,
                ),
            }),
        ));
    }

    fn push_checkpoint(events: &mut Vec<SessionEvent>, start: u64, end: u64, count: usize) {
        let seq = events.len() as u64;
        events.push(checkpoint_event(seq, start, end, count));
    }

    fn roles(payload: &Value) -> Vec<&str> {
        payload["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["role"].as_str().unwrap())
            .collect()
    }

    #[test]
    fn history_boot_without_compaction_loads_every_round() {
        let events = vec![
            event(
                0,
                "system/message",
                json!({ "message": Message::system("prompt") }),
            ),
            event(
                1,
                "user/message",
                serde_json::to_value(Message::user("first")).unwrap(),
            ),
            event(
                2,
                "assistant/message",
                json!({ "message": Message::assistant(vec![ContentBlock::text("r1")], "p", "m") }),
            ),
        ];
        let built = build_latest(&events, &[]);
        assert_eq!(built["hasMore"], false);
        assert_eq!(built["beforeSeq"], 1);
        assert_eq!(roles(&built), vec!["user", "assistant"]);
        let (messages, summary) = build_task_preview(&events);
        assert_eq!(
            roles(&json!({ "messages": messages })),
            vec!["user", "assistant"]
        );
        assert_eq!(messages[1]["text"], "r1");
        assert!(summary.is_null());
        assert!(built.get("stats").is_some());
    }

    #[test]
    fn task_preview_outline_records_process_counts_and_turn_reload_returns_tools() {
        let events = vec![
            event(
                1,
                "user/message",
                serde_json::to_value(Message::user("go")).unwrap(),
            ),
            event(
                2,
                "assistant/message",
                json!({
                    "stopReason": "stop",
                    "message": Message::assistant(
                        vec![
                            ContentBlock::reasoning("plan"),
                            ContentBlock::ToolCall {
                                id: "t1".into(),
                                name: "bash".into(),
                                arguments: "{\"cmd\":\"secret\"}".into(),
                            },
                            ContentBlock::text("done"),
                        ],
                        "p",
                        "m",
                    ),
                }),
            ),
            event(
                3,
                "tool/result",
                json!({
                    "message": Message::tool_result(
                        "t1",
                        vec![ContentBlock::text("SECRET OUTPUT")],
                        false,
                    ),
                }),
            ),
            event(
                4,
                "subagent/summary",
                json!({ "title": "Report", "summary": "All done", "files": [] }),
            ),
        ];
        let (messages, summary) = build_task_preview(&events);
        assert_eq!(messages[1]["text"], "done");
        assert_eq!(messages[1]["thinking"], "");
        assert_eq!(messages[1]["tools"], json!([]));
        assert_eq!(messages[1]["seq"], 2);
        assert_eq!(messages[1]["process"]["commands"], 1);
        assert_eq!(messages[1]["process"]["thoughts"], 1);
        assert_eq!(messages[1]["process"]["pending"], true);
        assert_eq!(summary["summary"], "All done");
        let payload = serde_json::to_string(&messages).unwrap();
        assert!(!payload.contains("SECRET OUTPUT"));
        assert!(!payload.contains("secret"));
        let turn = build_task_preview_turn(&events, 2).unwrap();
        assert_eq!(turn["seq"], 2);
        assert_eq!(turn["tools"][0]["name"], "bash");
        assert_eq!(turn["tools"][0]["content"], "SECRET OUTPUT");
        assert_eq!(turn["thinking"], "plan");
        let (full, _) = build_task_preview_full(&events);
        assert_eq!(full[1]["tools"][0]["content"], "SECRET OUTPUT");
        assert_eq!(full[1]["thinking"], "plan");
    }

    #[test]
    fn task_preview_outline_keeps_present_file_cards_without_tool_bodies() {
        let events = vec![
            event(
                1,
                "user/message",
                serde_json::to_value(Message::user("go")).unwrap(),
            ),
            event(
                2,
                "assistant/message",
                json!({
                    "stopReason": "stop",
                    "message": Message::assistant(
                        vec![
                            tool_call(
                                "c9",
                                "present",
                                json!({ "files": [{
                                    "path": "/tmp/game.html",
                                    "description": "贪吃蛇"
                                }] }),
                            ),
                            ContentBlock::text("done"),
                        ],
                        "p",
                        "m",
                    ),
                }),
            ),
            event(
                3,
                "tool/result",
                json!({
                    "message": Message::tool_result(
                        "c9",
                        vec![ContentBlock::text("Presented /tmp/game.html")],
                        false,
                    ),
                    "meta": {
                        "files": [{
                            "path": "/tmp/game.html",
                            "description": "贪吃蛇"
                        }]
                    },
                }),
            ),
        ];
        let (messages, _) = build_task_preview(&events);
        assert_eq!(messages[1]["tools"], json!([]));
        assert_eq!(messages[1]["presented"][0]["path"], "/tmp/game.html");
        assert_eq!(messages[1]["presented"][0]["description"], "贪吃蛇");
        let payload = serde_json::to_string(&messages).unwrap();
        assert!(!payload.contains("Presented /tmp/game.html"));
    }

    #[test]
    fn history_boot_pages_ten_rounds_and_keeps_checkpoints() {
        let mut events = Vec::new();
        push_round(&mut events, 0);
        push_round(&mut events, 1);
        // A checkpoint in the middle of a long session must not define a page
        // cut; it rides with the preceding round and stays visible there.
        push_checkpoint(&mut events, 1, 5, 6);
        for index in 2..12 {
            push_round(&mut events, index);
        }

        // Each round is 3 events; the checkpoint sits at seq 6, so round 2's
        // prompt is seq 7. Rounds 2..12 are the last ten.
        let latest = build_latest(&events, &[]);
        assert_eq!(latest["hasMore"], true);
        assert_eq!(latest["beforeSeq"], 7);
        assert_eq!(
            roles(&latest),
            std::iter::repeat(["user", "assistant"])
                .take(10)
                .flatten()
                .collect::<Vec<_>>()
        );
        assert!(latest["messages"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["role"] != "compact"));

        let older = build_older(&events, 7);
        assert_eq!(older["hasMore"], false);
        assert_eq!(older["beforeSeq"], 0);
        let messages = older["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 5);
        assert_eq!(messages[0]["text"], "prompt 0");
        assert_eq!(messages[1]["text"], "reply 0");
        // The tool result rides along with the assistant of the same round.
        assert_eq!(messages[1]["tools"][0]["content"], "result 0");
        assert_eq!(messages[2]["text"], "prompt 1");
        assert_eq!(messages[3]["text"], "reply 1");
        assert_eq!(messages[4]["role"], "compact");
        assert_eq!(messages[4]["count"], 6);
        assert_eq!(messages[4]["summary"], "summary");
    }

    #[test]
    fn child_session_stats_include_occupancy() {
        let events = vec![
            event(
                0,
                "assistant/message",
                json!({
                    "usage": {
                        "inputTokens": 100,
                        "outputTokens": 10,
                        "cacheReadTokens": 0,
                        "cacheWriteTokens": 0,
                    },
                }),
            ),
            event(
                1,
                "request/context",
                json!({ "contextWindow": 128000, "systemTokens": 50 }),
            ),
        ];
        let stats = child_session_stats(&events);
        assert_eq!(stats["pressureTokens"], 100);
        assert_eq!(stats["contextWindow"], 128000);
        assert_eq!(stats["systemTokens"], 50);
    }

    #[test]
    fn session_stats_count_disjoint_reasoning_and_abandoned_attempts() {
        let events = vec![
            event(0, "step/start", json!({ "turn": 1, "step": 1 })),
            event(
                1,
                "assistant/attempt",
                json!({
                    "turn": 1,
                    "step": 1,
                    "usage": {
                        "inputTokens": 10,
                        "outputTokens": 0,
                        "reasoningTokens": 8000,
                    },
                }),
            ),
            event(
                2,
                "xgrass/timing",
                json!({
                    "turn": 1,
                    "step": 1,
                    "decodeMs": 4000,
                    "durationMs": 5000,
                    "firstTokenMs": 200,
                }),
            ),
            event(3, "step/start", json!({ "turn": 1, "step": 2 })),
            event(
                4,
                "assistant/message",
                json!({
                    "turn": 1,
                    "step": 2,
                    "usage": {
                        "inputTokens": 20,
                        "outputTokens": 100,
                        "reasoningTokens": 50,
                    },
                }),
            ),
            event(
                5,
                "xgrass/timing",
                json!({
                    "turn": 1,
                    "step": 2,
                    "decodeMs": 500,
                    "durationMs": 800,
                    "firstTokenMs": 100,
                }),
            ),
        ];
        let stats = child_session_stats(&events);
        assert_eq!(stats["outputTokens"], 8100);
        assert_eq!(stats["decodeTokens"], 8100);
        assert_eq!(stats["steps"], 2);
        assert_eq!(stats["inputTokens"], 30);
    }

    #[test]
    fn ensure_stats_context_window_fills_missing_or_null_stats() {
        let mut stats = Value::Null;
        ensure_stats_context_window(&mut stats, Some(128_000));
        assert_eq!(stats["contextWindow"], 128_000);

        let mut stats = json!({ "pressureTokens": 100 });
        ensure_stats_context_window(&mut stats, Some(32_000));
        assert_eq!(stats["pressureTokens"], 100);
        assert_eq!(stats["contextWindow"], 32_000);

        let mut stats = json!({ "contextWindow": 64_000 });
        ensure_stats_context_window(&mut stats, Some(32_000));
        assert_eq!(stats["contextWindow"], 64_000);
    }

    #[test]
    fn a_recent_compaction_stays_on_the_latest_history_page() {
        let mut events = Vec::new();
        push_round(&mut events, 0);
        push_checkpoint(&mut events, 0, 2, 3);
        events.push(event(
            events.len() as u64,
            "user/message",
            serde_json::to_value(Message::user("after compact")).unwrap(),
        ));
        let latest = build_latest(&events, &[]);
        assert_eq!(roles(&latest), vec!["user", "assistant", "compact", "user"]);
        let compact = &latest["messages"][2];
        assert_eq!(compact["count"], 3);
        assert_eq!(compact["summary"], "summary");
        assert_eq!(latest["messages"][3]["text"], "after compact");
        let (outline, _) = build_task_preview(&events);
        assert_eq!(outline[2]["role"], "compact");
        assert_eq!(outline[2]["count"], 3);
        assert_eq!(outline[2]["summary"], "summary");
    }

    #[test]
    fn history_pages_walk_back_ten_rounds_at_a_time() {
        let mut events = Vec::new();
        for index in 0..25 {
            push_round(&mut events, index);
        }

        // 25 rounds page back as 10 newest, 10 middle, 5 oldest.
        let latest = build_latest(&events, &[]);
        assert_eq!(latest["hasMore"], true);
        assert_eq!(latest["beforeSeq"], 45); // round 15's prompt
        assert_eq!(latest["messages"].as_array().unwrap().len(), 20);

        let middle = build_older(&events, 45);
        assert_eq!(middle["hasMore"], true);
        assert_eq!(middle["beforeSeq"], 15); // round 5's prompt
        let messages = middle["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 20);
        assert_eq!(messages[0]["text"], "prompt 5");

        let oldest = build_older(&events, 15);
        assert_eq!(oldest["hasMore"], false);
        assert_eq!(oldest["beforeSeq"], 0);
        let messages = oldest["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 10);
        assert_eq!(messages[0]["text"], "prompt 0");
        assert_eq!(messages[9]["role"], "assistant");
    }

    #[test]
    fn build_fills_reminder_time_from_the_user_message() {
        let events = vec![event(
            0,
            "user/message",
            serde_json::to_value(Message::user(
                "[SCHEDULE REMINDER]\n<schedule-reminder>\n<title>喝水</title>\n多喝水\n</schedule-reminder>",
            ))
            .unwrap(),
        )];
        let built = build(&events, &[0], &[]);
        let message = &built["messages"][0];
        assert_eq!(message["reminder"]["title"], "喝水");
        assert_eq!(message["reminder"]["prompt"], "多喝水");
        assert_eq!(message["reminder"]["occurrenceAt"], 1_000i64);
    }

    #[test]
    fn a_stamped_job_notice_replays_as_a_card() {
        let mut source = xgrass_harness::llm::MessageSource::notice(
            "tool-jobs",
            "background job bash-1 (bash) finished completed",
        );
        source.extra.insert("jobId".into(), json!("bash-1"));
        source.extra.insert("jobKind".into(), json!("bash"));
        source.extra.insert("label".into(), json!("npm test"));
        source.extra.insert("status".into(), json!("completed"));
        source.extra.insert("output".into(), json!("all green"));
        let message = Message::injected(
            source,
            vec![ContentBlock::text(
                "background job bash-1 (bash) finished completed. Output:\nall green",
            )],
        );
        let built = build(
            &[event(
                0,
                "user/message",
                serde_json::to_value(message).unwrap(),
            )],
            &[0],
            &[],
        );
        let messages = built["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 1);
        let item = &messages[0];
        assert_eq!(item["role"], "job");
        assert_eq!(item["jobId"], "bash-1");
        assert_eq!(item["jobKind"], "bash");
        assert_eq!(item["label"], "npm test");
        assert_eq!(item["status"], "completed");
        assert_eq!(item["output"], "all green");
        assert_eq!(item["timestamp"], 1_000i64);
    }

    #[test]
    fn a_legacy_job_notice_body_still_replays_as_a_card() {
        let message = Message::injected(
            xgrass_harness::llm::MessageSource::notice(
                "tool-jobs",
                "background job bash-2 finished failed",
            ),
            vec![ContentBlock::text(
                "background job bash-2 finished failed. Output:\nboom",
            )],
        );
        let built = build(
            &[event(
                0,
                "user/message",
                serde_json::to_value(message).unwrap(),
            )],
            &[0],
            &[],
        );
        let messages = built["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 1);
        let item = &messages[0];
        assert_eq!(item["role"], "job");
        assert_eq!(item["jobId"], "bash-2");
        assert_eq!(item["status"], "failed");
        assert_eq!(item["output"], "boom");
        assert!(item.get("jobKind").is_none());
    }

    #[test]
    fn legacy_context_rows_without_optional_categories_still_load() {
        let events = vec![event(
            0,
            "request/context",
            json!({
                "contextWindow": 128000,
                "systemTokens": 1600,
                "toolsTokens": 8200,
                "messageTokens": 7700,
            }),
        )];
        let built = build(&events, &[], &[]);
        let stats = &built["stats"];
        assert_eq!(stats["systemTokens"], 1600);
        assert_eq!(stats["toolsTokens"], 8200);
        assert_eq!(stats["messageTokens"], 7700);
        assert!(stats.get("skillsTokens").is_none());
        assert!(stats.get("mcpTokens").is_none());
        assert!(stats.get("subagentTokens").is_none());
    }

    #[test]
    fn stats_fold_usage_timing_and_occupancy() {
        let usage = |input: u64, cache_read: u64, cache_write: u64, output: u64| {
            json!({
                "inputTokens": input,
                "outputTokens": output,
                "cacheReadTokens": cache_read,
                "cacheWriteTokens": cache_write,
            })
        };
        let events = vec![
            event(0, "turn/start", json!({ "turn": 1 })),
            event(1, "step/start", json!({ "turn": 1, "step": 1 })),
            event(
                2,
                "assistant/message",
                json!({
                    "turn": 1,
                    "step": 1,
                    "message": Message::assistant(vec![ContentBlock::text("one")], "p", "m"),
                    "usage": usage(100, 50, 10, 20),
                }),
            ),
            event(
                3,
                "xgrass/timing",
                json!({
                    "turn": 1,
                    "step": 1,
                    "firstTokenMs": 120,
                    "decodeMs": 500,
                    "durationMs": 900,
                }),
            ),
            event(4, "step/start", json!({ "turn": 2, "step": 1 })),
            event(
                5,
                "assistant/message",
                json!({
                    "turn": 2,
                    "step": 1,
                    "message": Message::assistant(vec![ContentBlock::text("two")], "p", "m"),
                    "usage": usage(30, 70, 0, 40),
                }),
            ),
            event(
                6,
                "xgrass/timing",
                json!({
                    "turn": 2,
                    "step": 1,
                    "firstTokenMs": 80,
                    "decodeMs": 250,
                    "durationMs": 400,
                }),
            ),
            event(
                7,
                "request/context",
                json!({
                    "contextWindow": 128000,
                    "systemTokens": 1600,
                    "toolsTokens": 8200,
                    "messageTokens": 7700,
                    "skillsTokens": 240,
                    "mcpTokens": 510,
                    "subagentTokens": 330,
                }),
            ),
        ];
        let built = build(&events, &[2, 5], &[]);
        let stats = &built["stats"];
        assert_eq!(stats["turns"], 2);
        assert_eq!(stats["steps"], 2);
        assert_eq!(stats["inputTokens"], 130);
        assert_eq!(stats["cacheReadTokens"], 120);
        assert_eq!(stats["cacheWriteTokens"], 10);
        assert_eq!(stats["outputTokens"], 60);
        assert_eq!(stats["pressureTokens"], 100);
        assert_eq!(stats["contextWindow"], 128000);
        assert_eq!(stats["systemTokens"], 1600);
        assert_eq!(stats["toolsTokens"], 8200);
        assert_eq!(stats["messageTokens"], 7700);
        assert_eq!(stats["skillsTokens"], 240);
        assert_eq!(stats["mcpTokens"], 510);
        assert_eq!(stats["subagentTokens"], 330);
        assert_eq!(stats["llmMs"], 1300);
        assert_eq!(stats["ttftMs"], 200);
        assert_eq!(stats["ttftSteps"], 2);
        assert_eq!(stats["decodeMs"], 750);
        assert_eq!(stats["decodeTokens"], 60);
    }

    #[test]
    fn worker_summaries_stay_with_their_own_rounds_across_a_continue() {
        let events = vec![
            event(
                0,
                "user/message",
                serde_json::to_value(Message::user("first round")).unwrap(),
            ),
            event(
                1,
                "assistant/message",
                json!({
                    "turn": 1,
                    "step": 1,
                    "stopReason": "stop",
                    "message": Message::assistant(
                        vec![ContentBlock::text("round one reply")],
                        "worker",
                        "model",
                    ),
                }),
            ),
            event(
                2,
                "subagent/summary",
                json!({
                    "title": "Round 1",
                    "summary": "First done.",
                    "files": [{ "path": "/tmp/one.md", "description": "One" }],
                }),
            ),
            event(
                3,
                "user/message",
                serde_json::to_value(Message::user("continue")).unwrap(),
            ),
            event(
                4,
                "assistant/message",
                json!({
                    "turn": 2,
                    "step": 1,
                    "stopReason": "stop",
                    "message": Message::assistant(
                        vec![ContentBlock::text("round two reply")],
                        "worker",
                        "model",
                    ),
                }),
            ),
            event(
                5,
                "subagent/summary",
                json!({
                    "title": "Round 2",
                    "summary": "Second done.",
                    "files": [],
                }),
            ),
        ];
        // Summaries are log-only events and never enter the replay surface.
        let built = build(&events, &[0, 1, 3, 4], &[]);
        let messages = built["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[1]["role"], "assistant");
        assert_eq!(messages[1]["workerSummary"]["title"], "Round 1");
        assert_eq!(messages[1]["workerSummary"]["summary"], "First done.");
        assert_eq!(
            messages[1]["workerSummary"]["files"][0]["path"],
            "/tmp/one.md"
        );
        assert_eq!(messages[2]["role"], "user");
        assert_eq!(messages[2]["text"], "continue");
        assert_eq!(messages[3]["role"], "assistant");
        assert_eq!(messages[3]["workerSummary"]["title"], "Round 2");
        assert_eq!(messages[3]["workerSummary"]["summary"], "Second done.");
        assert!(messages[3]["workerSummary"]["files"]
            .as_array()
            .unwrap()
            .is_empty());
    }

    #[test]
    fn a_summary_without_a_preceding_assistant_gets_its_own_row() {
        let events = vec![
            event(
                0,
                "user/message",
                serde_json::to_value(Message::user("inspect")).unwrap(),
            ),
            event(
                1,
                "subagent/summary",
                json!({ "title": "Only report", "summary": "All done.", "files": [] }),
            ),
        ];
        let built = build(&events, &[0], &[]);
        let messages = built["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[1]["role"], "assistant");
        assert_eq!(messages[1]["text"], "");
        assert_eq!(messages[1]["workerSummary"]["title"], "Only report");
        assert_eq!(messages[1]["workerSummary"]["summary"], "All done.");
    }

    fn app_record(id: &str, key: &str, channel: &str) -> Value {
        json!({
            "id": id,
            "appKey": key,
            "appId": "demo",
            "appName": "Demo App",
            "appChannel": channel,
            "appTaskId": if channel == "dev" { Some(7) } else { None },
            "text": format!("message {id}"),
            "markdown": format!("**message {id}**"),
            "metadata": { "n": 1 },
            "timestamp": 1_700_000_000_000i64,
        })
    }

    #[test]
    fn app_messages_replay_on_the_assistant_row_and_dedupe_repeated_events() {
        let events = vec![
            event(
                0,
                "user/message",
                serde_json::to_value(Message::user("run app")).unwrap(),
            ),
            event(
                1,
                "assistant/message",
                json!({
                    "turn": 1,
                    "step": 1,
                    "stopReason": "stop",
                    "message": Message::assistant(
                        vec![ContentBlock::text("Acknowledged.")],
                        "p",
                        "m",
                    ),
                }),
            ),
            event(
                2,
                "app/messages",
                json!({
                    "turn": 1,
                    "messages": [
                        app_record("m1", "dev:7:demo", "dev"),
                        app_record("m1", "dev:7:demo", "dev"),
                        app_record("m2", "release:demo", "release"),
                        { "broken": true }
                    ]
                }),
            ),
            // A repeated event (for example replayed after reconnect) must not
            // duplicate cards.
            event(
                3,
                "app/messages",
                json!({
                    "turn": 1,
                    "messages": [
                        app_record("m2", "release:demo", "release"),
                        app_record("m3", "dev:7:demo", "dev")
                    ]
                }),
            ),
        ];
        let built = build_latest(&events, &[]);
        let messages = built["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1]["role"], "assistant");
        let cards = messages[1]["appMessages"].as_array().unwrap();
        let ids: Vec<&str> = cards.iter().map(|c| c["id"].as_str().unwrap()).collect();
        assert_eq!(ids, vec!["m1", "m2", "m3"]);
        assert_eq!(cards[0]["appKey"], "dev:7:demo");
        assert_eq!(cards[0]["appName"], "Demo App");
        assert_eq!(cards[0]["appChannel"], "dev");
        assert_eq!(cards[1]["appChannel"], "release");
        assert_eq!(cards[0]["markdown"], "**message m1**");
    }

    #[test]
    fn app_messages_get_a_synthetic_row_when_no_assistant_reply_exists() {
        let events = vec![
            event(
                0,
                "user/message",
                serde_json::to_value(Message::user("run app")).unwrap(),
            ),
            event(
                1,
                "app/messages",
                json!({
                    "turn": 1,
                    "messages": [app_record("m1", "release:demo", "release")]
                }),
            ),
        ];
        let built = build_latest(&events, &[]);
        let messages = built["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1]["role"], "assistant");
        assert_eq!(messages[1]["text"], "");
        assert_eq!(messages[1]["appMessages"][0]["id"], "m1");
    }

    #[test]
    fn old_histories_omit_app_messages_and_stay_readable() {
        let events = vec![
            event(
                0,
                "user/message",
                serde_json::to_value(Message::user("hello")).unwrap(),
            ),
            event(
                1,
                "assistant/message",
                json!({
                    "turn": 1,
                    "step": 1,
                    "stopReason": "stop",
                    "message": Message::assistant(
                        vec![ContentBlock::text("Hi.")],
                        "p",
                        "m",
                    ),
                }),
            ),
        ];
        let built = build_latest(&events, &[]);
        let messages = built["messages"].as_array().unwrap();
        assert!(messages[1].get("appMessages").is_none());
        assert_eq!(messages[1]["text"], "Hi.");
    }

    #[test]
    fn windows_absolute_and_relative_same_task_presented_files_collapse() {
        let mut files = vec![json!({
            "path": "pelican-cycling.svg",
            "description": "relative",
            "taskId": 1
        })];
        merge_presented(
            &mut files,
            vec![json!({
                "path": "C:\\Users\\SKU1\\.xgrass-chat\\workspace\\tasks\\1\\pelican-cycling.svg",
                "description": "absolute"
            })],
        );
        assert_eq!(files.len(), 1);
        assert_eq!(
            files[0]["path"],
            "C:\\Users\\SKU1\\.xgrass-chat\\workspace\\tasks\\1\\pelican-cycling.svg"
        );
        assert_eq!(files[0]["description"], "absolute");
        assert_eq!(files[0]["taskId"], 1);
    }

    #[test]
    fn presented_files_in_different_tasks_do_not_collapse() {
        let mut files = vec![
            json!({ "path": "C:\\work\\tasks\\1\\pelican-cycling.svg", "taskId": 1 }),
            json!({ "path": "C:/work/tasks/2/pelican-cycling.svg", "taskId": 2 }),
        ];
        let mut incoming = vec![json!({ "path": "pelican-cycling.svg", "taskId": 2 })];
        merge_presented(&mut files, std::mem::take(&mut incoming));
        assert_eq!(files.len(), 2);
    }

    #[test]
    fn failed_thinking_attempt_replays_as_process_row_without_entering_surface() {
        let attempt = Message::assistant(
            vec![ContentBlock::Reasoning {
                text: "long private thinking".into(),
            }],
            "p",
            "m",
        );
        let events = vec![
            event(
                0,
                "user/message",
                serde_json::to_value(Message::user("answer")).unwrap(),
            ),
            event(1, "turn/start", json!({ "turn": 1 })),
            event(
                2,
                "assistant/attempt",
                json!({ "turn": 1, "step": 0, "message": attempt }),
            ),
            event(
                3,
                "turn/end",
                json!({
                    "turn": 1,
                    "reason": {
                        "kind": "error",
                        "error": { "code": "REASONING_BUDGET", "message": "reasoning budget exceeded" }
                    }
                }),
            ),
        ];
        let (outline, _) = build_task_preview(&events);
        let messages = outline.as_array().unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1]["role"], "assistant");
        assert_eq!(messages[1]["seq"], 2);
        assert!(messages[1]["process"]["thoughts"].as_u64().unwrap() >= 1);
        assert_eq!(messages[1]["process"]["pending"], true);
        assert_eq!(messages[1]["stopReason"], "error");
        assert_eq!(messages[1]["error"], "reasoning budget exceeded");
        let turn = build_task_preview_turn(&events, 2).expect("attempt turn");
        assert_eq!(turn["seq"], 2);
        assert!(turn["thinking"]
            .as_str()
            .unwrap()
            .contains("long private thinking"));
        let full = build_task_full_for_test(&events);
        assert!(full.iter().any(|message| message["role"] == "assistant"
            && message["seq"] == 2
            && message["thinking"] == "long private thinking"));
    }

    fn build_task_full_for_test(events: &[xgrass_harness::session::SessionEvent]) -> Vec<Value> {
        let (messages, _) = build_task_preview_full(events);
        messages.as_array().cloned().unwrap_or_default()
    }

    #[test]
    fn retried_attempt_before_a_successful_reply_is_not_duplicated() {
        let attempt = Message::assistant(
            vec![ContentBlock::Reasoning {
                text: "partial thought".into(),
            }],
            "p",
            "m",
        );
        let events = vec![
            event(
                0,
                "user/message",
                serde_json::to_value(Message::user("go")).unwrap(),
            ),
            event(1, "turn/start", json!({ "turn": 1 })),
            event(
                2,
                "assistant/attempt",
                json!({ "turn": 1, "step": 0, "message": attempt }),
            ),
            event(
                3,
                "assistant/message",
                json!({
                    "turn": 1,
                    "step": 0,
                    "stopReason": "stop",
                    "message": Message::assistant(vec![ContentBlock::text("done")], "p", "m"),
                }),
            ),
            event(
                4,
                "turn/end",
                json!({ "turn": 1, "reason": { "kind": "completed" } }),
            ),
        ];
        let (outline, _) = build_task_preview(&events);
        let messages = outline.as_array().unwrap();
        let assistants: Vec<&Value> = messages
            .iter()
            .filter(|item| item["role"] == "assistant")
            .collect();
        assert_eq!(assistants.len(), 1);
        assert_eq!(assistants[0]["text"], "done");
        assert_eq!(assistants[0]["seq"], 3);
    }

    #[test]
    fn raw_history_keeps_checkpoints_and_skips_prune_replacements() {
        let mut events = Vec::new();
        events.push(event(
            0,
            "user/message",
            serde_json::to_value(Message::user("question")).unwrap(),
        ));
        let call = Message::assistant(
            vec![tool_call("c1", "read", json!({ "file_path": "a" }))],
            "p",
            "m",
        );
        events.push(event(1, "assistant/message", json!({ "message": call })));
        let original = Message::tool_result(
            "c1",
            vec![ContentBlock::text("original full result")],
            false,
        );
        events.push(event(2, "tool/result", json!({ "message": original })));
        let pruned = Message::tool_result("c1", vec![ContentBlock::text("pruned copy")], false);
        let mut replacement = event(3, "tool/result", json!({ "message": pruned }));
        replacement.surface_op = Some(json!({ "op": "replace", "startSeq": 2, "endSeq": 2 }));
        replacement.source_event_seqs = Some(vec![2]);
        events.push(replacement);
        events.push(checkpoint_event(4, 0, 1, 2));
        events.push(event(
            5,
            "user/message",
            serde_json::to_value(Message::user("tail")).unwrap(),
        ));
        let payload = build_latest(&events, &[]);
        let messages = payload["messages"].as_array().unwrap();
        let texts: Vec<String> = messages
            .iter()
            .filter_map(|item| item.get("text").and_then(Value::as_str).map(str::to_string))
            .collect();
        assert!(texts.iter().any(|text| text == "question"));
        assert!(texts.iter().any(|text| text == "tail"));
        assert!(!texts.iter().any(|text| text == "summary"));
        let compact = messages
            .iter()
            .find(|item| item["role"] == "compact")
            .expect("compaction fold");
        assert_eq!(compact["count"], 2);
        assert_eq!(compact["summary"], "summary");
        let tools = messages
            .iter()
            .flat_map(|item| {
                item.get("tools")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["content"], "original full result");
        assert_ne!(tools[0]["content"], "pruned copy");
    }
}
