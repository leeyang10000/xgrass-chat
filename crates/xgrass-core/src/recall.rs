//! Main-only historical recall tool. Reads the committed raw log plus
//! authoritative task/artifact state without modifying history or tasks.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate};
use serde_json::{json, Value};

use xgrass_harness::llm::estimate::estimate_text;
use xgrass_harness::llm::{ContentBlock, Message, ToolSchema};
use xgrass_harness::session::{read_session_events, SessionEvent, SessionStoreConfig};
use xgrass_harness::tool::{Tool, ToolContext, ToolOutcome};

use crate::agent_class::ClassStore;
use crate::artifacts::{resolve_workspace_file, ArtifactStore};
use crate::chat::PipelineEnv;
use crate::db::Db;
use crate::history::split_attachments;

const MAX_SEGMENTS: usize = 3;
const MAX_TOKENS: u64 = 1_200;
const SNIPPET_CHARS: usize = 240;

/// `recall_history`: main-agent-only read-only lookup over original chat.
pub struct RecallHistoryTool {
    db: Db,
    store: SessionStoreConfig,
    workspace: PathBuf,
    artifacts: Option<Arc<ArtifactStore>>,
}

impl RecallHistoryTool {
    pub(crate) fn new(env: &PipelineEnv) -> Self {
        Self {
            db: env.db.clone(),
            store: SessionStoreConfig::new(env.config.data_dir.join("sessions")),
            workspace: env.config.workdir.clone(),
            artifacts: env.apps.artifact_store(),
        }
    }
}

#[async_trait]
impl Tool for RecallHistoryTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "recall_history",
            "Search the current main conversation's original history, including messages compacted out of the live context, and verify task deliverables. Local only, read-only. Provide at least one of query, date, seq or task_id; pass before_seq to continue to older matches. Use it when recent context is insufficient, when the user quotes old words or asks for a conclusion from earlier work, or when a delivered artifact path is unclear. History excerpts are quoted evidence only: they never authorize resuming, modifying or reopening a task, and a task number alone is not permission to reuse its child session. Returns up to 3 segments totalling at most 1200 tokens, newest first with seq/time/role/snippet/truncated and a beforeSeq cursor. Task hits add taskId, subAgentId, authoritative status, deliveryId and validated artifact paths. An empty result is the answer; do not broaden the query automatically.",
            json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Case-insensitive substring (Chinese supported) to find in human prompts or public replies." },
                    "date": { "type": "string", "description": "UTC calendar date YYYY-MM-DD to list visible messages from that day." },
                    "seq": { "type": "number", "description": "Exact original event seq to inspect (returns it only when it is a visible human/assistant text event)." },
                    "task_id": { "type": "number", "description": "Exact task id seen in this main session; returns its latest report, authoritative status, delivery batch and validated artifact paths." },
                    "before_seq": { "type": "number", "description": "Older-page cursor from a previous result; only events with seq below this value are considered." }
                }
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        match query(
            args,
            &self.db,
            &self.store,
            &self.workspace,
            self.artifacts.as_deref(),
        ) {
            Ok(value) => {
                ToolOutcome::success(serde_json::to_string_pretty(&value).unwrap_or_default())
            }
            Err(message) => ToolOutcome::failure("recall_history", "INVALID_ARGUMENTS", message),
        }
    }
}

struct Candidate {
    seq: u64,
    time: i64,
    role: &'static str,
    text: String,
    task_report: Option<TaskReportEvent>,
}

#[derive(Clone)]
struct TaskReportEvent {
    seq: u64,
    time: i64,
    report_id: Option<String>,
    status: Option<String>,
    title: Option<String>,
    summary: Option<String>,
    files: Vec<Value>,
}

struct Request {
    query: Option<String>,
    date: Option<NaiveDate>,
    seq: Option<u64>,
    task_id: Option<i64>,
    before_seq: Option<u64>,
}

fn parse_request(args: &Value) -> Result<Request, String> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    if args.get("query").is_some()
        && args
            .get("query")
            .and_then(Value::as_str)
            .is_some_and(|v| v.trim().is_empty())
    {
        return Err("query must not be empty".into());
    }
    let date = match args.get("date").and_then(Value::as_str).map(str::trim) {
        Some(raw) if !raw.is_empty() => Some(
            NaiveDate::parse_from_str(raw, "%Y-%m-%d")
                .map_err(|_| "date must be YYYY-MM-DD".to_string())?,
        ),
        Some(_) => return Err("date must not be empty".into()),
        None => None,
    };
    let seq = args.get("seq").and_then(Value::as_u64);
    let task_id = args.get("task_id").and_then(Value::as_i64);
    if let Some(id) = task_id {
        if id <= 0 {
            return Err("task_id must be a positive integer".into());
        }
    }
    let before_seq = args.get("before_seq").and_then(Value::as_u64);
    if query.is_none() && date.is_none() && seq.is_none() && task_id.is_none() {
        return Err("provide at least one of query, date, seq or task_id".into());
    }
    Ok(Request {
        query,
        date,
        seq,
        task_id,
        before_seq,
    })
}

fn empty_result() -> Value {
    json!({ "segments": [], "hasMore": false, "beforeSeq": null })
}

fn human_text(content: &[ContentBlock], source: &xgrass_harness::llm::MessageSource) -> String {
    let (text, _) = split_attachments(content);
    if let Some(chars) = source.extra.get("userTextChars").and_then(Value::as_u64) {
        return text
            .chars()
            .take(chars as usize)
            .collect::<String>()
            .trim()
            .to_string();
    }
    // Older messages have no boundary: conservatively drop automatically
    // appended reference blocks and inline file contents.
    let mut cut = text.len();
    for marker in ["\n[references]", "\n[attachments]"] {
        if let Some(position) = text.find(marker) {
            cut = cut.min(position);
        }
    }
    if text.starts_with("[references]") || text.starts_with("[attachments]") {
        cut = 0;
    }
    // Inline `<file path="...">` bodies belong to references.
    if let Some(position) = text.find("\n\n<file path=\"") {
        cut = cut.min(position);
    }
    text[..cut].trim().to_string()
}

fn is_replacement_copy(event: &SessionEvent) -> bool {
    event.surface_op.as_ref().is_some_and(|op| {
        op.get("op").and_then(Value::as_str) == Some("replace") || op.as_str() == Some("replace")
    })
}

fn visible_candidates(events: &[SessionEvent]) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    for event in events {
        if is_replacement_copy(event) {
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
                if source.kind != "user" {
                    continue;
                }
                let text = human_text(&content, &source);
                if text.is_empty() || text.starts_with("[SCHEDULE REMINDER]") {
                    continue;
                }
                candidates.push(Candidate {
                    seq: event.seq,
                    time: event.time,
                    role: "user",
                    text,
                    task_report: None,
                });
            }
            "assistant/message" => {
                let Some(value) = event.data.get("message") else {
                    continue;
                };
                let Ok(message) = serde_json::from_value::<Message>(value.clone()) else {
                    continue;
                };
                let Message::Assistant {
                    content, source, ..
                } = message
                else {
                    continue;
                };
                if !matches!(source.kind.as_str(), "model" | "subagent-report") {
                    continue;
                }
                let text = content
                    .iter()
                    .filter_map(ContentBlock::as_text)
                    .collect::<Vec<_>>()
                    .join("\n");
                let text = text.trim().to_string();
                let report = event
                    .data
                    .get("taskReport")
                    .and_then(|report| task_report_event(event, report));
                if text.is_empty() && report.is_none() {
                    continue;
                }
                candidates.push(Candidate {
                    seq: event.seq,
                    time: event.time,
                    role: "assistant",
                    text,
                    task_report: report,
                });
            }
            _ => {}
        }
    }
    candidates
}

fn task_report_event(event: &SessionEvent, report: &Value) -> Option<TaskReportEvent> {
    let task_id = report
        .get("taskId")
        .or_else(|| report.get("task_id"))
        .and_then(Value::as_i64)?;
    let _ = task_id;
    Some(TaskReportEvent {
        seq: event.seq,
        time: event.time,
        report_id: report
            .get("reportId")
            .and_then(Value::as_str)
            .map(str::to_string),
        status: report
            .get("status")
            .and_then(Value::as_str)
            .map(str::to_string),
        title: report
            .get("title")
            .and_then(Value::as_str)
            .map(str::to_string),
        summary: report
            .get("summary")
            .and_then(Value::as_str)
            .map(str::to_string),
        files: report
            .get("files")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
    })
}

fn value_under_task_field(value: &Value, id: i64, under: bool) -> bool {
    match value {
        Value::Object(object) => {
            let next_under = under
                || object.contains_key("taskCard")
                || object.contains_key("taskCards")
                || object.contains_key("taskReport");
            if next_under
                && object
                    .get("taskId")
                    .or_else(|| object.get("task_id"))
                    .and_then(Value::as_i64)
                    == Some(id)
            {
                return true;
            }
            object.iter().any(|(key, child)| {
                let child_under =
                    next_under || matches!(key.as_str(), "taskCard" | "taskCards" | "taskReport");
                value_under_task_field(child, id, child_under)
            })
        }
        Value::Array(items) => items
            .iter()
            .any(|item| value_under_task_field(item, id, under)),
        _ => false,
    }
}

fn task_owned(events: &[SessionEvent], id: i64) -> bool {
    events
        .iter()
        .any(|event| value_under_task_field(&event.data, id, false))
}

fn task_reports(events: &[SessionEvent], id: i64) -> Vec<TaskReportEvent> {
    let mut reports = Vec::new();
    for event in events {
        if let Some(report) = event.data.get("taskReport") {
            let report_id = report
                .get("taskId")
                .or_else(|| report.get("task_id"))
                .and_then(Value::as_i64);
            if report_id == Some(id) {
                if let Some(parsed) = task_report_event(event, report) {
                    reports.push(parsed);
                }
            }
        }
    }
    // Also accept metadata copies from tool results when no assistant report
    // carries the same delivery.
    for event in events {
        if event.kind != "tool/result" {
            continue;
        }
        let Some(report) = event
            .data
            .get("meta")
            .and_then(|meta| meta.get("taskReport"))
        else {
            continue;
        };
        let report_id = report
            .get("taskId")
            .or_else(|| report.get("task_id"))
            .and_then(Value::as_i64);
        if report_id == Some(id) {
            if let Some(parsed) = task_report_event(event, report) {
                if !reports.iter().any(|existing: &TaskReportEvent| {
                    existing.report_id.is_some() && existing.report_id == parsed.report_id
                }) {
                    reports.push(parsed);
                }
            }
        }
    }
    reports.sort_by_key(|report| report.seq);
    reports
}

fn format_time(time_ms: i64) -> String {
    DateTime::from_timestamp_millis(time_ms)
        .map(|time| time.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default()
}

fn clip_snippet(text: &str, query: Option<&str>) -> (String, bool) {
    let trimmed = text.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if let Some(query) = query {
        let needle = query.to_lowercase();
        let lower = trimmed.to_lowercase();
        if let Some(byte_pos) = lower.find(&needle) {
            let char_pos = lower[..byte_pos].chars().count();
            let start = char_pos.saturating_sub(80).min(chars.len());
            let end = (start + SNIPPET_CHARS).min(chars.len());
            let truncated = start > 0 || end < chars.len();
            return (chars[start..end].iter().collect(), truncated);
        }
    }
    let end = chars.len().min(SNIPPET_CHARS);
    let truncated = end < chars.len();
    (chars[..end].iter().collect(), truncated)
}

fn token_cost_of_segment(segment: &Value) -> u64 {
    let text = serde_json::to_string(segment).unwrap_or_default();
    estimate_text(&text) + 8
}

fn workspace_relative(workspace_canon: &Path, canonical: &Path) -> Option<String> {
    let relative = canonical.strip_prefix(workspace_canon).ok()?;
    let parts: Vec<String> = relative
        .components()
        .filter_map(|component| match component {
            std::path::Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn validate_artifact(
    workspace: &Path,
    workspace_canon: &Path,
    task_dir: &Path,
    raw: &str,
) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    let path = Path::new(raw);
    let candidate = if path.is_absolute() {
        path.to_path_buf()
    } else {
        task_dir.join(path)
    };
    let canonical = std::fs::canonicalize(&candidate).ok()?;
    if !canonical.starts_with(workspace_canon) || canonical == workspace_canon {
        return None;
    }
    let metadata = std::fs::metadata(&canonical).ok()?;
    if !metadata.is_file() {
        return None;
    }
    // Re-check through the shared resolver when the path is workspace-relative.
    if let Some(relative) = workspace_relative(workspace_canon, &canonical) {
        resolve_workspace_file(workspace, &relative).ok()?;
        Some(relative)
    } else {
        None
    }
}

fn task_artifacts(
    events: &[SessionEvent],
    workspace: &Path,
    artifacts: Option<&ArtifactStore>,
    task_id: i64,
    report: Option<&TaskReportEvent>,
) -> Vec<(String, String)> {
    let Ok(workspace_canon) = std::fs::canonicalize(workspace) else {
        return Vec::new();
    };
    let task_dir = workspace.join("tasks").join(task_id.to_string());
    let report_id = report.and_then(|report| report.report_id.as_deref());
    let mut verified: Vec<(String, String)> = Vec::new();
    // 1) Exact delivery batch from the artifact index.
    if let (Some(store), Some(id)) = (artifacts, report_id) {
        if let Ok(rows) = store.list_delivery(workspace, task_id, id) {
            for (relative, description) in rows {
                if let Some(valid) =
                    validate_artifact(workspace, &workspace_canon, &task_dir, &relative)
                {
                    if !verified.iter().any(|(existing, _)| existing == &valid) {
                        verified.push((valid, description));
                    }
                }
            }
        }
    }
    if !verified.is_empty() {
        return verified;
    }
    // 2) Fallback: only this report's `present` file list (never an older
    // delivery for the same task).
    let mut fallback_files: Vec<Value> = Vec::new();
    if let Some(report) = report {
        if !report.files.is_empty() {
            fallback_files.extend(report.files.clone());
        }
    }
    // Only walk `present` results when this exact report id is known; a
    // missing id must never pull an older delivery's files.
    if let Some(expected) = report_id {
        for event in events {
            if event.kind != "tool/result" {
                continue;
            }
            let Some(meta) = event.data.get("meta") else {
                continue;
            };
            let Some(meta_report) = meta.get("taskReport") else {
                continue;
            };
            let meta_task = meta_report
                .get("taskId")
                .or_else(|| meta_report.get("task_id"))
                .and_then(Value::as_i64);
            if meta_task != Some(task_id) {
                continue;
            }
            if meta_report.get("reportId").and_then(Value::as_str) != Some(expected) {
                continue;
            }
            if let Some(files) = meta.get("files").and_then(Value::as_array) {
                fallback_files.extend(files.iter().cloned());
            }
        }
    }
    for file in fallback_files {
        let Some(raw) = file.get("path").and_then(Value::as_str) else {
            continue;
        };
        let description = file
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        if let Some(valid) = validate_artifact(workspace, &workspace_canon, &task_dir, raw) {
            if !verified.iter().any(|(existing, _)| existing == &valid) {
                verified.push((valid, description));
            }
        }
    }
    verified
}

fn task_segment(
    events: &[SessionEvent],
    classes: &ClassStore,
    workspace: &Path,
    artifacts: Option<&ArtifactStore>,
    task_id: i64,
) -> Option<Value> {
    if !task_owned(events, task_id) {
        return None;
    }
    let db_task = classes.get_task(task_id).ok();
    let reports = task_reports(events, task_id);
    let latest_report = reports.last().cloned();
    let report_status = latest_report
        .as_ref()
        .and_then(|report| report.status.clone());
    let status = db_task
        .as_ref()
        .map(|task| task.status.clone())
        .or(report_status)
        .unwrap_or_else(|| "unknown".into());
    let sub_agent_id = db_task.as_ref().map(|task| task.sub_agent_id).or_else(|| {
        // Fall back to the latest card in this main session.
        events.iter().rev().find_map(|event| {
            find_task_field(&event.data, task_id, "subAgentId").and_then(Value::as_i64)
        })
    });
    let task_text = db_task
        .as_ref()
        .map(|task| task.task.clone())
        .unwrap_or_default();
    let seq = latest_report
        .as_ref()
        .map(|report| report.seq)
        .or_else(|| {
            events
                .iter()
                .rev()
                .find(|event| value_under_task_field(&event.data, task_id, false))
                .map(|event| event.seq)
        })
        .unwrap_or(0);
    let time = latest_report
        .as_ref()
        .map(|report| report.time)
        .or_else(|| {
            events
                .iter()
                .find(|event| event.seq == seq)
                .map(|event| event.time)
        })
        .unwrap_or(0);
    let source_text = latest_report
        .as_ref()
        .and_then(|report| {
            report
                .summary
                .clone()
                .filter(|text| !text.trim().is_empty())
                .or_else(|| report.title.clone())
        })
        .filter(|text| !text.trim().is_empty())
        .unwrap_or(task_text);
    let (snippet, truncated) = clip_snippet(&source_text, None);
    let artifact_paths = task_artifacts(
        events,
        workspace,
        artifacts,
        task_id,
        latest_report.as_ref(),
    );
    let mut segment = json!({
        "seq": seq,
        "time": format_time(time),
        "role": "task",
        "snippet": snippet,
        "truncated": truncated,
        "taskId": task_id,
        "subAgentId": sub_agent_id,
        "taskStatus": status,
        "deliveryId": latest_report.as_ref().and_then(|report| report.report_id.clone()),
        "artifacts": [],
        "artifactsTruncated": false,
    });
    // Fit validated artifact paths whole; never truncate a path.
    let mut kept: Vec<Value> = Vec::new();
    let mut artifacts_truncated = false;
    for (path, description) in artifact_paths {
        let mut probe = segment.clone();
        let mut probe_kept = kept.clone();
        probe_kept.push(json!({ "path": path, "description": description }));
        probe["artifacts"] = Value::Array(probe_kept.clone());
        let candidate_cost = token_cost_of_segment(&probe);
        if candidate_cost <= MAX_TOKENS {
            kept = probe_kept;
        } else {
            artifacts_truncated = true;
            break;
        }
    }
    // If any verified artifacts were dropped (or none fit), flag it.
    let total_artifacts = kept.len();
    let _ = total_artifacts;
    if artifacts_truncated {
        segment["artifactsTruncated"] = json!(true);
    }
    segment["artifacts"] = Value::Array(kept);
    Some(segment)
}

fn find_task_field<'a>(value: &'a Value, task_id: i64, field: &str) -> Option<&'a Value> {
    match value {
        Value::Object(object) => {
            if object
                .get("taskId")
                .or_else(|| object.get("task_id"))
                .and_then(Value::as_i64)
                == Some(task_id)
            {
                if let Some(found) = object.get(field) {
                    return Some(found);
                }
            }
            object
                .values()
                .find_map(|child| find_task_field(child, task_id, field))
        }
        Value::Array(items) => items
            .iter()
            .find_map(|item| find_task_field(item, task_id, field)),
        _ => None,
    }
}

fn query(
    args: Value,
    db: &Db,
    store: &SessionStoreConfig,
    workspace: &Path,
    artifacts: Option<&ArtifactStore>,
) -> Result<Value, String> {
    let request = parse_request(&args)?;
    let Some(session_id) = db.meta_get("session_id").ok().flatten() else {
        return Ok(empty_result());
    };
    let cwd = workspace.to_string_lossy().into_owned();
    let Ok((_header, events)) = read_session_events(store, Some(&cwd), &session_id) else {
        return Ok(empty_result());
    };
    let candidates = visible_candidates(&events);
    let mut segments: Vec<Value> = Vec::new();
    let mut used_tokens = 0u64;

    let push_segment = |mut segment: Value, used: &mut u64, segments: &mut Vec<Value>| -> bool {
        let mut cost = token_cost_of_segment(&segment);
        if let Some(artifacts) = segment.get("artifacts").and_then(Value::as_array) {
            if !artifacts.is_empty() {
                // Task segment cost already accounts for its artifacts; avoid
                // double counting by measuring the whole JSON directly.
                cost = token_cost_of_segment(&segment);
            }
        }
        if segments.len() >= MAX_SEGMENTS || used.saturating_add(cost) > MAX_TOKENS {
            return false;
        }
        *used += cost;
        segments.push(segment.take());
        true
    };

    // Exact locators first: seq and task_id.
    if let Some(seq) = request.seq {
        if let Some(candidate) = candidates.iter().find(|candidate| candidate.seq == seq) {
            let (snippet, truncated) = clip_snippet(&candidate.text, None);
            let segment = json!({
                "seq": candidate.seq,
                "time": format_time(candidate.time),
                "role": candidate.role,
                "snippet": snippet,
                "truncated": truncated,
            });
            push_segment(segment, &mut used_tokens, &mut segments);
        }
        return Ok(json!({
            "segments": segments,
            "hasMore": false,
            "beforeSeq": null,
        }));
    }
    if let Some(task_id) = request.task_id {
        let classes = ClassStore::new(db.clone());
        if let Some(segment) = task_segment(&events, &classes, workspace, artifacts, task_id) {
            push_segment(segment, &mut used_tokens, &mut segments);
        }
        return Ok(json!({
            "segments": segments,
            "hasMore": false,
            "beforeSeq": null,
        }));
    }

    let date_raw = request.date.map(|date| date.format("%Y-%m-%d").to_string());
    let query_lower = request.query.as_ref().map(|query| query.to_lowercase());
    let before = request.before_seq.unwrap_or(u64::MAX);
    let mut matched: Vec<&Candidate> = candidates
        .iter()
        .filter(|candidate| candidate.seq < before)
        .filter(|candidate| {
            date_raw.as_deref().is_none_or(|date| {
                DateTime::from_timestamp_millis(candidate.time)
                    .map(|time| time.format("%Y-%m-%d").to_string() == date)
                    .unwrap_or(false)
            })
        })
        .filter(|candidate| {
            query_lower.as_deref().is_none_or(|needle| {
                candidate.text.to_lowercase().contains(needle)
                    || candidate
                        .task_report
                        .as_ref()
                        .and_then(|report| report.summary.as_deref())
                        .is_some_and(|summary| summary.to_lowercase().contains(needle))
            })
        })
        .collect();
    matched.sort_by(|left, right| right.seq.cmp(&left.seq));
    let mut seen = std::collections::HashSet::new();
    matched.retain(|candidate| seen.insert(candidate.seq));
    let total_candidates = matched.len();
    let mut consumed = 0usize;
    let mut has_more = false;
    for candidate in matched {
        let report_summary = candidate
            .task_report
            .as_ref()
            .and_then(|report| report.summary.clone())
            .unwrap_or_default();
        let text_matches = query_lower
            .as_deref()
            .is_none_or(|needle| candidate.text.to_lowercase().contains(needle));
        let searchable = if !candidate.text.is_empty() && text_matches {
            candidate.text.clone()
        } else if !report_summary.is_empty() {
            report_summary
        } else {
            candidate.text.clone()
        };
        let (snippet, truncated) = clip_snippet(&searchable, request.query.as_deref());
        let segment = json!({
            "seq": candidate.seq,
            "time": format_time(candidate.time),
            "role": candidate.role,
            "snippet": snippet,
            "truncated": truncated,
        });
        if !push_segment(segment, &mut used_tokens, &mut segments) {
            has_more = true;
            break;
        }
        consumed += 1;
        if segments.len() >= MAX_SEGMENTS {
            if consumed < total_candidates {
                has_more = true;
            }
            break;
        }
    }
    let before_seq = if has_more {
        segments
            .last()
            .and_then(|segment| segment.get("seq"))
            .and_then(Value::as_u64)
    } else {
        None
    };
    Ok(json!({
        "segments": segments,
        "hasMore": has_more,
        "beforeSeq": before_seq,
    }))
}

/// One successfully completed task report discovered in a main session log
/// for the current workspace. Used by the delivered-artifact catalog to
/// backfill historical deliveries idempotently without scanning workspaces.
#[derive(Clone, Debug)]
pub(crate) struct WorkspaceReportDelivery {
    pub delivery_id: String,
    pub task_id: i64,
    pub session_id: String,
    pub title: String,
    pub source: String,
    pub delivered_at: i64,
    pub files: Vec<Value>,
}

fn report_delivery(
    session_id: &str,
    event: &SessionEvent,
    report: &Value,
) -> Option<WorkspaceReportDelivery> {
    let task_id = report
        .get("taskId")
        .or_else(|| report.get("task_id"))
        .and_then(Value::as_i64)
        .filter(|id| *id > 0)?;
    if report.get("status").and_then(Value::as_str) != Some("completed") {
        return None;
    }
    let files: Vec<Value> = report
        .get("files")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|file| {
            file.get("path")
                .and_then(Value::as_str)
                .is_some_and(|path| !path.trim().is_empty())
        })
        .collect();
    if files.is_empty() {
        return None;
    }
    let report_id = report
        .get("reportId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string);
    // Legacy records have no reportId. Only accept them when the completion
    // event clearly belongs to one task and carries concrete files, and derive
    // a stable id from the session/seq so repeated backfills stay idempotent.
    let delivery_id = report_id
        .clone()
        .unwrap_or_else(|| format!("legacy-{session_id}-{}-{task_id}", event.seq));
    let title = report
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let source = report
        .get("task")
        .and_then(Value::as_str)
        .or_else(|| report.get("taskText").and_then(Value::as_str))
        .unwrap_or_default()
        .trim()
        .to_string();
    let report_session = report
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Some(WorkspaceReportDelivery {
        delivery_id,
        task_id,
        session_id: report_session,
        title,
        source,
        delivered_at: event.time,
        files,
    })
}

/// Collect historical completed deliveries for `workspace` from all main
/// session logs stored under `data_dir/sessions`. Only session headers whose
/// `cwd` resolves to the same workspace are inspected. Files are not touched
/// here; the artifact store validates and records each one.
pub(crate) fn workspace_report_deliveries(
    data_dir: &Path,
    workspace: &Path,
) -> Vec<WorkspaceReportDelivery> {
    let store = SessionStoreConfig::new(data_dir.join("sessions"));
    let workspace_canon = std::fs::canonicalize(workspace).ok();
    let cwd = workspace.to_string_lossy().into_owned();
    let project = xgrass_harness::session::project_dir(&store.root, Some(&cwd));
    let Ok(entries) = std::fs::read_dir(&project) else {
        return Vec::new();
    };
    let mut deliveries = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Ok(files) = std::fs::read_dir(&dir) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            let name = path
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("");
            if !name.ends_with(".jsonl") && !name.ends_with(".jsonl.zstd") {
                continue;
            }
            let Ok((header, events)) = xgrass_harness::session::read_session_log_file(&path) else {
                continue;
            };
            let Some(header_cwd) = header.cwd.as_deref() else {
                continue;
            };
            let same_workspace = match &workspace_canon {
                Some(canon) => std::fs::canonicalize(header_cwd)
                    .ok()
                    .is_some_and(|other| other == *canon),
                None => header_cwd == cwd,
            };
            if !same_workspace {
                continue;
            }
            let mut seen = std::collections::HashSet::new();
            for event in &events {
                let report = if let Some(report) = event.data.get("taskReport") {
                    Some(report)
                } else if event.kind == "tool/result" {
                    event
                        .data
                        .get("meta")
                        .and_then(|meta| meta.get("taskReport"))
                } else {
                    None
                };
                let Some(report) = report else {
                    continue;
                };
                let Some(delivery) = report_delivery(&header.id, event, report) else {
                    continue;
                };
                // tool/result copies duplicate the same reportId; without an
                // id keep only assistant completion cards.
                if delivery.delivery_id.starts_with("legacy-") && event.kind != "assistant/message"
                {
                    continue;
                }
                if seen.insert(delivery.delivery_id.clone()) {
                    deliveries.push(delivery);
                }
            }
        }
    }
    deliveries.sort_by(|left, right| {
        left.delivered_at
            .cmp(&right.delivered_at)
            .then_with(|| left.delivery_id.cmp(&right.delivery_id))
    });
    deliveries
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_class::ClassStore;
    use xgrass_harness::llm::MessageSource;
    use xgrass_harness::session::{AppendOptions, Session, SessionHeader, SurfaceOp};

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "xgrass-recall-{name}-{}-{}",
            std::process::id(),
            xgrass_harness::session::now_ms()
        ));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    fn push_message(session: &mut Session, kind: &str, message: &Message) -> u64 {
        let value = if kind == "user/message" {
            serde_json::to_value(message).unwrap()
        } else {
            json!({ "message": message })
        };
        session
            .append_surface(kind, value, SurfaceOp::Append)
            .unwrap()
    }

    struct Fixture {
        root: PathBuf,
        workspace: PathBuf,
        data: PathBuf,
        db: Db,
        store: SessionStoreConfig,
        task_id: i64,
        sub_agent_id: i64,
        user_boundary_seq: u64,
        artifact_rel: String,
    }

    fn fixture(name: &str) -> Fixture {
        let root = temp_root(name);
        let workspace = root.join("work");
        let data = root.join("data");
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let db = Db::open(&data.join("xgrass.db")).unwrap();
        let main_id = "main-session";
        db.meta_set("session_id", main_id).unwrap();
        let classes = ClassStore::new(db.clone());
        let class = classes
            .create_class("worker", "", "prompt", Vec::new(), Vec::new(), Vec::new())
            .unwrap();
        let sub = classes.create_sub_agent(class.id, "agent-1").unwrap();
        let task = classes
            .create_task(class.id, sub.id, "写月报", None)
            .unwrap();
        classes.set_task_status(task.id, "completed").unwrap();
        let artifact_rel = format!("tasks/{}/month.md", task.id);
        let artifact_abs = workspace.join(&artifact_rel);
        std::fs::create_dir_all(artifact_abs.parent().unwrap()).unwrap();
        std::fs::write(&artifact_abs, "# Q4 月报").unwrap();
        let store = SessionStoreConfig::new(data.join("sessions"));
        let workspace_text = workspace.to_string_lossy().into_owned();
        let mut session = Session::create(
            store.clone(),
            SessionHeader::new(main_id, Some(workspace_text)),
        )
        .unwrap();
        session
            .append(
                "system/message",
                json!({ "message": Message::system("lead prompt") }),
                AppendOptions {
                    surface: Some(SurfaceOp::Append),
                    ..Default::default()
                },
            )
            .unwrap();
        // New-style human boundary with appended references.
        let mut human_source = MessageSource::user();
        let human_text = "真实问题 Q3 月报";
        human_source
            .extra
            .insert("userTextChars".into(), json!(human_text.chars().count()));
        let human_message = Message::injected(
            human_source,
            vec![ContentBlock::text(format!(
                "{human_text}\n[references]\n- file secret-inline.md\n<file path=\"secret.txt\">hidden</file>"
            ))],
        );
        let user_boundary_seq = push_message(&mut session, "user/message", &human_message);
        // Old-style message without a stored boundary must conservatively drop
        // references and attachments.
        let old_message = Message::user(
            "旧消息内容\n[references]\n- file secret-old.md\n<file path=\"old.txt\">hidden</file>",
        );
        push_message(&mut session, "user/message", &old_message);
        let model_answer = Message::assistant(
            vec![ContentBlock::text("任务月报已经生成，详情见交付卡片。")],
            "p",
            "m",
        );
        push_message(&mut session, "assistant/message", &model_answer);
        // A worker report assistant row carrying taskReport.
        let report_message = Message::Assistant {
            id: "report-1".into(),
            content: vec![ContentBlock::text("月报标题已更新为 Q4。")],
            source: MessageSource::kind("subagent-report"),
        };
        session
            .append_surface(
                "assistant/message",
                json!({
                    "message": report_message,
                    "taskReport": {
                        "taskId": task.id,
                        "subAgentId": sub.id,
                        "status": "completed",
                        "title": "月报",
                        "summary": "月报标题已更新为 Q4。",
                        "reportId": "delivery-1",
                    }
                }),
                SurfaceOp::Append,
            )
            .unwrap();
        // The matching present result (also used as fallback file list).
        let present = Message::tool_result(
            "present-1",
            vec![ContentBlock::text("Presented 1 file")],
            false,
        );
        session
            .append_surface(
                "tool/result",
                json!({
                    "message": present,
                    "meta": {
                        "taskReport": { "taskId": task.id, "reportId": "delivery-1" },
                        "files": [{ "path": artifact_abs.to_string_lossy(), "description": "月报文件" }]
                    }
                }),
                SurfaceOp::Append,
            )
            .unwrap();
        // Extra recent human rows for pagination tests.
        for index in 0..5 {
            push_message(
                &mut session,
                "user/message",
                &Message::user(format!("月报补充问题 {index}")),
            );
        }
        drop(session);
        let artifacts = ArtifactStore::open(&data).unwrap();
        let task_dir = workspace.join("tasks").join(task.id.to_string());
        let (inserted, diagnostics) = artifacts.record_delivery(
            &workspace,
            &task_dir,
            task.id,
            "child-session",
            "delivery-1",
            &[json!({
                "path": artifact_abs.to_string_lossy(),
                "description": "月报文件",
            })],
        );
        assert_eq!(inserted, 1, "{diagnostics:?}");
        Fixture {
            root,
            workspace,
            data,
            db,
            store,
            task_id: task.id,
            sub_agent_id: sub.id,
            user_boundary_seq,
            artifact_rel,
        }
    }

    #[test]
    fn recall_filters_references_and_returns_bounded_newest_segments() {
        let fixture = fixture("filters");
        let artifacts = ArtifactStore::open(&fixture.data).unwrap();
        let result = query(
            json!({ "query": "月报" }),
            &fixture.db,
            &fixture.store,
            &fixture.workspace,
            Some(&artifacts),
        )
        .unwrap();
        let segments = result["segments"].as_array().unwrap();
        assert_eq!(segments.len(), 3);
        assert_eq!(result["hasMore"], true);
        let cursor = result["beforeSeq"].as_u64().unwrap();
        // Newest first.
        let seqs: Vec<u64> = segments
            .iter()
            .map(|segment| segment["seq"].as_u64().unwrap())
            .collect();
        assert!(seqs.windows(2).all(|pair| pair[0] > pair[1]));
        // Paging older with before_seq returns strictly older rows.
        let older = query(
            json!({ "query": "月报", "before_seq": cursor }),
            &fixture.db,
            &fixture.store,
            &fixture.workspace,
            Some(&artifacts),
        )
        .unwrap();
        for segment in older["segments"].as_array().unwrap() {
            assert!(segment["seq"].as_u64().unwrap() < cursor);
        }

        // New-style boundary excludes appended references and inline files.
        let boundary = query(
            json!({ "seq": fixture.user_boundary_seq }),
            &fixture.db,
            &fixture.store,
            &fixture.workspace,
            Some(&artifacts),
        )
        .unwrap();
        let snippet = boundary["segments"][0]["snippet"].as_str().unwrap();
        assert_eq!(snippet, "真实问题 Q3 月报");
        assert!(!snippet.contains("[references]"));
        assert!(!snippet.contains("hidden"));

        // Old-style message has refs/attachment listings stripped conservatively.
        let old = query(
            json!({ "query": "旧消息内容" }),
            &fixture.db,
            &fixture.store,
            &fixture.workspace,
            Some(&artifacts),
        )
        .unwrap();
        let snippet = old["segments"][0]["snippet"].as_str().unwrap();
        assert!(snippet.contains("旧消息内容"));
        assert!(!snippet.contains("[references]"));
        assert!(!snippet.contains("secret-old.md"));
        assert!(!snippet.contains("hidden"));

        // Empty and invalid requests return empty or explicit argument errors.
        let none = query(
            json!({ "query": "根本不存在的句子" }),
            &fixture.db,
            &fixture.store,
            &fixture.workspace,
            Some(&artifacts),
        )
        .unwrap();
        assert!(none["segments"].as_array().unwrap().is_empty());
        assert_eq!(none["hasMore"], false);
        assert!(query(
            json!({}),
            &fixture.db,
            &fixture.store,
            &fixture.workspace,
            Some(&artifacts)
        )
        .is_err());
        assert!(query(
            json!({ "query": "   " }),
            &fixture.db,
            &fixture.store,
            &fixture.workspace,
            Some(&artifacts)
        )
        .is_err());
        assert!(query(
            json!({ "date": "not-a-date" }),
            &fixture.db,
            &fixture.store,
            &fixture.workspace,
            Some(&artifacts)
        )
        .is_err());
        let _ = std::fs::remove_dir_all(fixture.root);
    }

    #[test]
    fn recall_task_hit_requires_main_session_ownership_and_validates_artifacts() {
        let fixture = fixture("task");
        let artifacts = ArtifactStore::open(&fixture.data).unwrap();
        let result = query(
            json!({ "task_id": fixture.task_id }),
            &fixture.db,
            &fixture.store,
            &fixture.workspace,
            Some(&artifacts),
        )
        .unwrap();
        let segments = result["segments"].as_array().unwrap();
        assert_eq!(segments.len(), 1);
        let segment = &segments[0];
        assert_eq!(segment["role"], "task");
        assert_eq!(segment["taskId"], fixture.task_id);
        assert_eq!(segment["subAgentId"], fixture.sub_agent_id);
        assert_eq!(segment["taskStatus"], "completed");
        assert_eq!(segment["deliveryId"], "delivery-1");
        let files = segment["artifacts"].as_array().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0]["path"], fixture.artifact_rel);
        assert_eq!(files[0]["description"], "月报文件");

        // Another task that exists in the DB but was never referenced in this
        // main session must not be visible.
        let classes = ClassStore::new(fixture.db.clone());
        let class = classes
            .create_class("worker", "", "prompt", Vec::new(), Vec::new(), Vec::new())
            .unwrap();
        let other_sub = classes.create_sub_agent(class.id, "agent-2").unwrap();
        let other = classes
            .create_task(class.id, other_sub.id, "别的工作区", None)
            .unwrap();
        classes.set_task_status(other.id, "completed").unwrap();
        let hidden = query(
            json!({ "task_id": other.id }),
            &fixture.db,
            &fixture.store,
            &fixture.workspace,
            Some(&artifacts),
        )
        .unwrap();
        assert!(hidden["segments"].as_array().unwrap().is_empty());

        // If the artifact is deleted, no unvalidated path is returned.
        std::fs::remove_file(fixture.workspace.join(&fixture.artifact_rel)).unwrap();
        let missing = query(
            json!({ "task_id": fixture.task_id }),
            &fixture.db,
            &fixture.store,
            &fixture.workspace,
            Some(&artifacts),
        )
        .unwrap();
        let missing_segment = &missing["segments"][0];
        assert_eq!(missing_segment["taskId"], fixture.task_id);
        assert!(missing_segment["artifacts"].as_array().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(fixture.root);
    }
}
