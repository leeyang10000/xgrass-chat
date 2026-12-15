//! Serialized shapes for per-turn workspace change summaries.

use serde::{Deserialize, Serialize};

fn is_false(value: &bool) -> bool {
    !*value
}

/// One file changed during a turn, with line counts from git or from the
/// whole-file captures around its file-tool edits.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceChangedFile {
    /// Path relative to the Session working directory, or an absolute path
    /// outside it.
    pub path: String,
    /// Sort key and label: relative inside the working directory, a `../` path
    /// for repository files above it, a `~` path under the home directory,
    /// otherwise the absolute path. Always slash-separated.
    pub display: String,
    /// Lines added; zero for a binary or oversized file.
    #[serde(default)]
    pub added: u64,
    /// Lines deleted; zero for a binary or oversized file.
    #[serde(default)]
    pub deleted: u64,
    /// True when git reported the file as binary, or a captured side holds a
    /// NUL byte.
    #[serde(default, skip_serializing_if = "is_false")]
    pub binary: bool,
    /// True when a captured side exceeded `maxFileBytes`; the file is listed
    /// without counts or comparison.
    #[serde(default, skip_serializing_if = "is_false")]
    pub oversized: bool,
    /// Before/after comparison embedded in the summary so a reloaded
    /// transcript can still open the diff without a live host cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<WorkspaceFileDiff>,
}

/// One unified-diff hunk with three context lines; every line keeps its `+`,
/// `-`, or space prefix.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceDiffHunk {
    /// First line of the hunk in the turn-start content, 1-based.
    pub old_start: u64,
    /// Lines of the hunk taken from the turn-start content.
    pub old_lines: u64,
    /// First line of the hunk in the turn-end content, 1-based.
    pub new_start: u64,
    /// Lines of the hunk taken from the turn-end content.
    pub new_lines: u64,
    /// Hunk body in order, each line prefixed with `+`, `-`, or a space.
    pub lines: Vec<String>,
}

/// The comparison of one listed file's turn-start and turn-end contents.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceFileDiff {
    /// `text`, `binary`, or `oversized`.
    pub kind: String,
    /// Whether the file existed at turn start.
    #[serde(default)]
    pub before: bool,
    /// Whether the file existed at turn end.
    #[serde(default)]
    pub after: bool,
    /// Hunks in file order; empty when both sides hold the same lines.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hunks: Vec<WorkspaceDiffHunk>,
    /// True when the line comparison exceeded the diff budget and every line
    /// is shown as replaced.
    #[serde(default, skip_serializing_if = "is_false")]
    pub coarse: bool,
}

/// The two snapshot tree ids of a git-recorded turn.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSnapshot {
    pub before: String,
    pub after: String,
}

/// Files changed during one turn. The same shape is persisted in the child
/// session's `workspace/changes` event, merged onto the parent report's
/// `assistant/message`, and returned to the UI.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceChangesSummary {
    /// The turn whose file changes this summary describes. Zero for a merged
    /// report summary.
    pub turn: u64,
    /// The Session working directory `path` values are relative to.
    #[serde(default)]
    pub cwd: String,
    /// Changed files in `display` order, capped at `maxFiles`.
    #[serde(default)]
    pub files: Vec<WorkspaceChangedFile>,
    /// Complete changed-file count, including files omitted by the cap.
    #[serde(default)]
    pub total: usize,
    /// Lines added over every changed file, including files omitted by the cap.
    #[serde(default)]
    pub added: u64,
    /// Lines deleted over every changed file, including files omitted by the cap.
    #[serde(default)]
    pub deleted: u64,
    /// Git tree ids of the turn-start and turn-end snapshots; absent when no
    /// snapshot was taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<WorkspaceSnapshot>,
}
