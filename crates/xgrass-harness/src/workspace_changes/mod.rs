//! Workspace change summaries for one agent turn.
//!
//! A per-session [`TurnRecorder`] snapshots the repository (through a private
//! git object store and scratch index), captures file-tool targets before
//! mutation, and produces a summary at turn end. Repositories are optional:
//! without git or outside a repository the summary lists file-tool edits only.
//! The summary embeds the before/after comparison so reloaded sessions in the
//! UI can still open the diff.

pub mod diff;
pub mod git;
pub mod paths;
pub mod recorder;
pub mod types;

use std::collections::BTreeMap;

use crate::session::SessionEvent;

pub use recorder::{TurnRecorder, WorkspaceChangesGate, WorkspaceChangesLimits};
pub use types::{
    WorkspaceChangedFile, WorkspaceChangesSummary, WorkspaceDiffHunk, WorkspaceFileDiff,
    WorkspaceSnapshot,
};

/// Merge every `workspace/changes` event in a child session log by file path
/// (a later summary replaces an earlier entry and its counts), producing the
/// summary attached to a worker report. `None` when the log has no files.
pub fn merge_session_events(events: &[SessionEvent]) -> Option<WorkspaceChangesSummary> {
    let mut by_path: BTreeMap<String, WorkspaceChangedFile> = BTreeMap::new();
    let mut cwd = String::new();
    let mut seen = false;
    for event in events {
        if event.kind != "workspace/changes" {
            continue;
        }
        let Ok(summary) =
            serde_json::from_value::<WorkspaceChangesSummary>(event.data.clone())
        else {
            continue;
        };
        seen = true;
        if !summary.cwd.is_empty() {
            cwd = summary.cwd;
        }
        for file in summary.files {
            by_path.insert(file.path.clone(), file);
        }
    }
    if !seen || by_path.is_empty() {
        return None;
    }
    let mut files: Vec<WorkspaceChangedFile> = by_path.into_values().collect();
    files.sort_by(|a, b| a.display.cmp(&b.display));
    let total = files.len();
    let added = files.iter().map(|file| file.added).sum();
    let deleted = files.iter().map(|file| file.deleted).sum();
    Some(WorkspaceChangesSummary {
        turn: 0,
        cwd,
        files,
        total,
        added,
        deleted,
        snapshot: None,
    })
}
