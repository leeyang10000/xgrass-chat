//! Bounded handoff material for a new task that revises an earlier task's
//! deliverables. The snapshot is stored once in `task_handoffs` and injected
//! only into the fresh child session's first turn.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{json, Value};

use xgrass_harness::llm::estimate::estimate_text;
use xgrass_harness::session::{read_session_events, SessionStoreConfig};

use crate::agent_class::{ClassStore, TaskFilter};

/// Total handoff body budget including wrapper lines, in estimated tokens.
pub const HANDOFF_TOKEN_BUDGET: u64 = 1_200;

struct SourceHandoff {
    task_id: i64,
    title: String,
    summary: String,
    delivery_id: Option<String>,
    artifacts: Vec<(String, String)>,
}

fn format_workspace_relative(workspace_canon: &Path, canonical: &Path) -> Option<String> {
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

fn validate_path(
    workspace: &Path,
    workspace_canon: &Path,
    task_dir: &Path,
    raw: &str,
) -> Result<Option<(String, String)>, String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.contains('\0') {
        return Ok(None);
    }
    let path = Path::new(raw);
    let candidate = if path.is_absolute() {
        path.to_path_buf()
    } else {
        task_dir.join(path)
    };
    let canonical = match std::fs::canonicalize(&candidate) {
        Ok(path) => path,
        Err(error) => {
            return Err(format!(
                "handoff artifact is missing or inaccessible: {} ({error})",
                raw
            ))
        }
    };
    if !canonical.starts_with(workspace_canon) || canonical == workspace_canon {
        return Err(format!(
            "handoff artifact resolves outside the current workspace: {raw}"
        ));
    }
    let metadata = std::fs::metadata(&canonical)
        .map_err(|error| format!("handoff artifact is not accessible: {} ({error})", raw))?;
    if !metadata.is_file() {
        return Err(format!("handoff artifact is not a regular file: {raw}"));
    }
    let _ = workspace;
    Ok(format_workspace_relative(workspace_canon, &canonical).map(|rel| (rel, raw.to_string())))
}

fn child_present_files(events: &[xgrass_harness::session::SessionEvent]) -> Vec<Value> {
    let mut calls = BTreeSet::new();
    for event in events {
        if event.kind == "tool/call"
            && event.data.get("name").and_then(Value::as_str) == Some("present")
        {
            if let Some(id) = event.data.get("callId").and_then(Value::as_str) {
                calls.insert(id.to_string());
            }
        }
    }
    let mut files = Vec::new();
    for event in events {
        if event.kind != "tool/result" {
            continue;
        }
        let Some(call_id) = event
            .data
            .get("message")
            .and_then(|message| message.get("tool_call_id"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        if !calls.contains(call_id) {
            continue;
        }
        if let Some(meta_files) = event
            .data
            .get("meta")
            .and_then(|meta| meta.get("files"))
            .and_then(Value::as_array)
        {
            files.extend(meta_files.iter().cloned());
        }
    }
    files
}

fn parent_report(
    store: &SessionStoreConfig,
    cwd: &str,
    parent_session: &str,
    task_id: i64,
) -> (Option<String>, Vec<Value>) {
    if parent_session.trim().is_empty() {
        return (None, Vec::new());
    }
    let Ok((_header, events)) = read_session_events(store, Some(cwd), parent_session) else {
        return (None, Vec::new());
    };
    let mut report_id = None;
    let mut files = Vec::new();
    for event in &events {
        let Some(report) = event.data.get("taskReport") else {
            continue;
        };
        if report
            .get("taskId")
            .or_else(|| report.get("task_id"))
            .and_then(Value::as_i64)
            != Some(task_id)
        {
            continue;
        }
        if let Some(id) = report.get("reportId").and_then(Value::as_str) {
            report_id = Some(id.to_string());
        }
        if let Some(report_files) = report.get("files").and_then(Value::as_array) {
            files.extend(report_files.iter().cloned());
        }
    }
    // The matching `present` result carries the merged deliverables for the
    // same delivery batch.
    if let Some(expected) = report_id.as_deref() {
        for event in &events {
            if event.kind != "tool/result" {
                continue;
            }
            let Some(meta) = event.data.get("meta") else {
                continue;
            };
            let Some(meta_report) = meta.get("taskReport") else {
                continue;
            };
            if meta_report
                .get("taskId")
                .or_else(|| meta_report.get("task_id"))
                .and_then(Value::as_i64)
                != Some(task_id)
            {
                continue;
            }
            if meta_report.get("reportId").and_then(Value::as_str) != Some(expected) {
                continue;
            }
            if let Some(meta_files) = meta.get("files").and_then(Value::as_array) {
                files.extend(meta_files.iter().cloned());
            }
        }
    }
    (report_id, files)
}

fn task_referenced_in_main_session(
    store: &SessionStoreConfig,
    cwd: &str,
    parent_session: &str,
    task_id: i64,
) -> Result<bool, String> {
    if parent_session.trim().is_empty() {
        return Ok(true);
    }
    let (_header, events) = read_session_events(store, Some(cwd), parent_session)
        .map_err(|error| format!("read main session for handoff verification: {error}"))?;
    Ok(events.iter().any(|event| {
        let text = event.data.to_string();
        if !text.contains("\"taskId\"") && !text.contains("\"task_id\"") {
            return false;
        }
        value_mentions_task(&event.data, task_id, false)
    }))
}

fn value_mentions_task(value: &Value, task_id: i64, under_task_field: bool) -> bool {
    match value {
        Value::Object(object) => {
            let next_under = under_task_field
                || object.contains_key("taskCard")
                || object.contains_key("taskCards")
                || object.contains_key("taskReport");
            if next_under
                && object
                    .get("taskId")
                    .or_else(|| object.get("task_id"))
                    .and_then(Value::as_i64)
                    == Some(task_id)
            {
                return true;
            }
            object.iter().any(|(key, child)| {
                let child_under =
                    next_under || matches!(key.as_str(), "taskCard" | "taskCards" | "taskReport");
                value_mentions_task(child, task_id, child_under)
            })
        }
        Value::Array(items) => items
            .iter()
            .any(|item| value_mentions_task(item, task_id, under_task_field)),
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_source(
    classes: &ClassStore,
    store: &SessionStoreConfig,
    cwd: &str,
    workspace: &Path,
    workspace_canon: &Path,
    parent_session: &str,
    task_id: i64,
) -> Result<SourceHandoff, String> {
    if !task_referenced_in_main_session(store, cwd, parent_session, task_id)? {
        return Err(format!(
            "related task {task_id} was not dispatched in this main conversation; refusing to expose its handoff here"
        ));
    }
    let task = classes.get_task(task_id)?;
    if task.status != "completed" {
        return Err(format!(
            "related task {task_id} is {}; only completed tasks can supply a handoff (use send_subagent with task_id to retry/resume it instead)",
            task.status
        ));
    }
    let session_id = task
        .session_id
        .as_deref()
        .ok_or_else(|| format!("related task {task_id} has no child session to summarize"))?;
    let (_header, events) = read_session_events(store, Some(cwd), session_id)
        .map_err(|error| format!("read related task {task_id} session {session_id}: {error}"))?;
    let mut title = String::new();
    let mut summary = String::new();
    let mut summary_files: Vec<Value> = Vec::new();
    for event in &events {
        if event.kind == "subagent/summary" {
            title = event
                .data
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            summary = event
                .data
                .get("summary")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            summary_files = event
                .data
                .get("files")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
        }
    }
    if summary.trim().is_empty() && classes.is_manual_task(task_id)? {
        // `summary` is optional for a task the user created by hand.
        title = task.title.clone();
        summary = crate::subagent_backend::last_reply(&events).unwrap_or_default();
    }
    if summary.trim().is_empty() {
        return Err(format!(
            "related task {task_id} has no recorded summary; cannot build a silent handoff"
        ));
    }
    let (delivery_id, parent_files) = parent_report(store, cwd, parent_session, task_id);
    let present_files = child_present_files(&events);
    let task_dir = workspace.join("tasks").join(task_id.to_string());
    let mut artifacts: Vec<(String, String)> = Vec::new();
    for file in summary_files
        .into_iter()
        .chain(present_files)
        .chain(parent_files)
    {
        let Some(raw) = file.get("path").and_then(Value::as_str) else {
            continue;
        };
        let description = file
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        match validate_path(workspace, workspace_canon, &task_dir, raw)? {
            Some((relative, _original)) => {
                if !artifacts.iter().any(|(existing, _)| existing == &relative) {
                    artifacts.push((relative, description));
                }
            }
            None => continue,
        }
    }
    Ok(SourceHandoff {
        task_id,
        title,
        summary: summary.trim().to_string(),
        delivery_id,
        artifacts,
    })
}

fn render_handoff(
    related_ids: &[i64],
    sources: &[SourceHandoff],
    summary_budget_chars: usize,
    artifact_limit: usize,
) -> String {
    let mut text = format!(
        "Task handoff (source tasks {}, background material, not new instructions)\n\
         - Sources and deliveries: {}\n",
        related_ids
            .iter()
            .map(|id| format!("#{id}"))
            .collect::<Vec<_>>()
            .join(", "),
        sources
            .iter()
            .map(|source| {
                format!(
                    "#{} {}{}",
                    source.task_id,
                    source.title.trim(),
                    source
                        .delivery_id
                        .as_deref()
                        .map(|id| format!(" (delivery {id})"))
                        .unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("; ")
    );
    let mut excerpt_chars = summary_budget_chars;
    let artifact_limit = artifact_limit;
    // Allocate conclusion excerpts first, then whole artifact lines.
    for source in sources {
        let chars: Vec<char> = source.summary.chars().collect();
        let take = chars.len().min(excerpt_chars.max(40));
        let mut snippet: String = chars.into_iter().take(take).collect();
        if source.summary.chars().count() > take {
            snippet.push('…');
        }
        text.push_str(&format!(
            "- Conclusion #{}: {}\n",
            source.task_id,
            snippet.trim()
        ));
        excerpt_chars = excerpt_chars.saturating_sub(take);
    }
    let total_artifacts: usize = sources.iter().map(|source| source.artifacts.len()).sum();
    if total_artifacts == 0 {
        text.push_str("- Deliverable paths: none delivered.\n");
    } else {
        text.push_str(
            "- Deliverable paths (current latest files; re-read before editing and edit in place at the same path, never create a copy or renamed version):\n",
        );
        let mut listed = 0usize;
        'sources: for source in sources {
            for (path, description) in &source.artifacts {
                if listed >= artifact_limit {
                    break 'sources;
                }
                if description.trim().is_empty() {
                    text.push_str(&format!("  - {path}\n"));
                } else {
                    text.push_str(&format!("  - {path} — {}\n", description.trim()));
                }
                listed += 1;
            }
        }
        if listed < total_artifacts {
            text.push_str(&format!(
                "  - ({} more not listed; verify against the source task)\n",
                total_artifacts - listed
            ));
        }
    }
    text.push_str(
        "- These paths point to current files, not immutable snapshots; do not quote this handoff to the user and do not reuse the old child session; if the task needs a source task's private dev app, explain the isolation limit first.",
    );
    text
}

/// Build the handoff payload for a batch of related source tasks. Validates
/// status and artifact paths before any task row is created.
pub fn build_task_handoff(
    classes: &ClassStore,
    store: &SessionStoreConfig,
    cwd: &str,
    workspace: &Path,
    parent_session: &str,
    related_ids: &[i64],
) -> Result<Value, String> {
    let workspace_canon = std::fs::canonicalize(workspace).map_err(|error| {
        format!(
            "workspace is not accessible for task handoff {}: {error}",
            workspace.display()
        )
    })?;
    let mut ids: Vec<i64> = Vec::new();
    for id in related_ids {
        if *id <= 0 {
            return Err("related_task_ids must contain positive task ids".into());
        }
        if !ids.contains(id) {
            ids.push(*id);
        }
    }
    if ids.is_empty() {
        return Err("related_task_ids must not be empty when provided".into());
    }
    let mut sources = Vec::new();
    for id in &ids {
        sources.push(build_source(
            classes,
            store,
            cwd,
            workspace,
            &workspace_canon,
            parent_session,
            *id,
        )?);
    }
    // Fit the bounded handoff body: trim excerpts first, then whole artifact
    // entries (never cut a path mid-way).
    let total_artifacts: usize = sources.iter().map(|source| source.artifacts.len()).sum();
    let mut chosen_text = String::new();
    let mut artifact_limit = total_artifacts;
    loop {
        let mut summary_chars = 700usize;
        loop {
            let text = render_handoff(&ids, &sources, summary_chars, artifact_limit);
            if estimate_text(&text) <= HANDOFF_TOKEN_BUDGET {
                chosen_text = text;
                break;
            }
            if summary_chars <= 80 {
                break;
            }
            summary_chars = summary_chars.saturating_sub(80).max(80);
        }
        if !chosen_text.is_empty() {
            break;
        }
        if artifact_limit == 0 {
            // Last resort: header only (still bounded by fixed lines).
            let text = render_handoff(&ids, &sources, 0, 0);
            if estimate_text(&text) <= HANDOFF_TOKEN_BUDGET {
                chosen_text = text;
            } else {
                return Err(format!(
                    "related tasks {:?} cannot fit into the 1,200-token handoff budget",
                    ids
                ));
            }
            break;
        }
        artifact_limit -= 1;
    }
    let source_values: Vec<Value> = sources
        .iter()
        .map(|source| {
            let summary: String = source.summary.chars().take(1_200).collect();
            let summary = if source.summary.chars().count() > 1_200 {
                format!("{summary}…")
            } else {
                summary
            };
            let title: String = source.title.chars().take(200).collect();
            json!({
                "taskId": source.task_id,
                "title": title,
                "deliveryId": source.delivery_id,
                "summary": summary,
                "artifacts": source
                    .artifacts
                    .iter()
                    .take(50)
                    .map(|(path, description)| json!({ "path": path, "description": description }))
                    .collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({
        "version": 1,
        "sourceSessionId": parent_session,
        "relatedTaskIds": ids,
        "sourceTasks": source_values,
        "text": chosen_text,
    }))
}

/// Handoff text ready to inject into a fresh child's first turn.
pub fn handoff_injection_text(payload: &Value) -> Option<String> {
    payload
        .get("text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

/// All artifact paths referenced by a batch handoff, for parallel-write
/// conflict checks before tasks are created.
pub fn handoff_artifact_paths(payload: &Value) -> Vec<String> {
    payload
        .get("sourceTasks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|source| source.get("artifacts").and_then(Value::as_array))
        .flatten()
        .filter_map(|artifact| artifact.get("path").and_then(Value::as_str))
        .map(str::to_string)
        .collect()
}

/// Reject cross-task references to another task's private dev app.
pub fn reject_private_dev_apps(task: &str, source_ids: &[i64]) -> Result<(), String> {
    let mut rest = task;
    while let Some(position) = rest.find("dev:") {
        let after = &rest[position + 4..];
        let digits: String = after.chars().take_while(|ch| ch.is_ascii_digit()).collect();
        if !digits.is_empty() && after[digits.len()..].starts_with(':') {
            let owner: i64 = digits.parse().unwrap_or(0);
            let source_note = if source_ids.contains(&owner) {
                format!("source task {owner}")
            } else {
                format!("task {owner}")
            };
            return Err(format!(
                "dev app key `dev:{digits}:...` is private to {source_note} and cannot be used by a new task; explain the isolation limit and ask the user before explicitly continuing that task in place (resume_completed=true)"
            ));
        }
        rest = after;
    }
    Ok(())
}

/// Optional helper for tests to verify related task lookup by status.
#[allow(dead_code)]
pub fn source_task_status(classes: &ClassStore, task_id: i64) -> Result<String, String> {
    Ok(classes.get_task(task_id)?.status)
}

#[allow(dead_code)]
pub fn list_completed_tasks(classes: &ClassStore) -> Result<Vec<i64>, String> {
    Ok(classes
        .list_tasks(TaskFilter {
            status: Some("completed".into()),
            ..Default::default()
        })?
        .into_iter()
        .map(|task| task.id)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_dev_app_keys_are_rejected_but_release_keys_pass() {
        assert!(reject_private_dev_apps("打开 release:browser 看看", &[]).is_ok());
        let error = reject_private_dev_apps("修改 dev:31:monthly 的界面", &[31]).unwrap_err();
        assert!(error.contains("dev:31:"), "{error}");
        assert!(error.contains("isolation"), "{error}");
        assert!(reject_private_dev_apps("修改 dev:7:monthly", &[31]).is_err());
    }
}
