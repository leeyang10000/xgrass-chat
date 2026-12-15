//! Per-Session turn recorder: snapshots, captures around file-tool edits, the
//! turn-end diff, and the embedded comparison summary.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;
use tokio::sync::Mutex as AsyncMutex;

use crate::host::RuntimePaths;
use crate::tool::{ToolCallRequest, ToolContext, ToolGate, ToolOutcome};

use super::diff::{is_binary_bytes, text_diff};
use super::git::{
    blob_bytes, diff_trees, gitlink_paths, ignored_paths, locate_git_workspace, resolve_git,
    snapshot_tree, tree_blob, GitRunner, GitWorkspace, NumstatEntry,
};
use super::paths::{
    canonical_path, display_path_of, durable_path_of, home_dir, is_inside, is_temporary_path,
    relative_path, temporary_roots, to_posix,
};
use super::types::{
    WorkspaceChangedFile, WorkspaceChangesSummary, WorkspaceFileDiff, WorkspaceSnapshot,
};

/// Default git command timeout, matching DSH.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(3);
/// Default in-memory stdout cap for one git command.
pub const DEFAULT_OUTPUT_MAX_BYTES: usize = 8 * 1024 * 1024;
/// Maximum files carried by one summary.
pub const DEFAULT_MAX_FILES: usize = 500;
/// Inclusive byte cap on a captured copy and a snapshot blob read for a diff.
pub const DEFAULT_MAX_FILE_BYTES: usize = 2 * 1024 * 1024;

/// Bounds for snapshots, captures and summaries.
#[derive(Clone, Debug)]
pub struct WorkspaceChangesLimits {
    pub timeout: Duration,
    pub output_max_bytes: usize,
    pub max_files: usize,
    pub max_file_bytes: usize,
}

impl Default for WorkspaceChangesLimits {
    fn default() -> Self {
        Self {
            timeout: DEFAULT_TIMEOUT,
            output_max_bytes: DEFAULT_OUTPUT_MAX_BYTES,
            max_files: DEFAULT_MAX_FILES,
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
        }
    }
}

#[derive(Clone, Debug)]
enum Capture {
    Absent,
    Oversized,
    File { bytes: Vec<u8>, binary: bool },
}

impl Capture {
    fn read(path: &Path, max_bytes: usize) -> Option<Self> {
        let metadata = match std::fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Some(Capture::Absent)
            }
            Err(_) => return None,
        };
        if !metadata.is_file() {
            return None;
        }
        if metadata.len() > max_bytes as u64 {
            return Some(Capture::Oversized);
        }
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Some(Capture::Absent)
            }
            Err(_) => return None,
        };
        let mut bytes = Vec::new();
        if file
            .take(max_bytes as u64 + 1)
            .read_to_end(&mut bytes)
            .is_err()
        {
            return None;
        }
        if bytes.len() > max_bytes {
            return Some(Capture::Oversized);
        }
        let binary = is_binary_bytes(&bytes);
        Some(Capture::File { bytes, binary })
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Capture::Absent, Capture::Absent) => true,
            (
                Capture::File { bytes: left, .. },
                Capture::File { bytes: right, .. },
            ) => left == right,
            _ => false,
        }
    }

    fn is_binary(&self) -> bool {
        matches!(self, Capture::File { binary: true, .. })
    }

    fn is_oversized(&self) -> bool {
        matches!(self, Capture::Oversized)
    }

    fn existed(&self) -> bool {
        !matches!(self, Capture::Absent)
    }

    fn text(&self) -> Option<String> {
        match self {
            Capture::File { bytes, .. } => Some(String::from_utf8_lossy(bytes).into_owned()),
            _ => None,
        }
    }
}

struct RepoState {
    workspace: GitWorkspace,
}

struct ActiveTurn {
    turn: u64,
    cwd_raw: PathBuf,
    canonical_cwd: PathBuf,
    home: Option<PathBuf>,
    temporary_roots: Vec<PathBuf>,
    repo: Option<RepoState>,
    baseline_tree: Option<String>,
    snapshot_failed: bool,
    captures: HashMap<PathBuf, Capture>,
}

struct RecorderState {
    active: Option<ActiveTurn>,
    git_resolved: bool,
    git: Option<GitRunner>,
}

/// Records one session's turns. `start_turn` snapshots the repository baseline;
/// [`WorkspaceChangesGate`] captures each file-tool mutation target before it
/// runs; `finish_turn` diffs the turn and returns the summary. It never appends
/// to the session itself, so the agent loop controls event ordering.
pub struct TurnRecorder {
    cwd: PathBuf,
    runtime: Option<Arc<RuntimePaths>>,
    limits: WorkspaceChangesLimits,
    state: AsyncMutex<RecorderState>,
    scratch: Mutex<Option<PathBuf>>,
}

impl Drop for TurnRecorder {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.scratch.lock() {
            if let Some(dir) = guard.take() {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
}

impl TurnRecorder {
    /// Build a recorder rooted at `cwd`. The optional runtime PATH lets bundled
    /// git win over the system executable.
    pub fn new(cwd: impl Into<PathBuf>, runtime: Option<Arc<RuntimePaths>>) -> Self {
        Self::with_limits(cwd, runtime, WorkspaceChangesLimits::default())
    }

    /// Build a recorder with explicit bounds (tests and future settings).
    pub fn with_limits(
        cwd: impl Into<PathBuf>,
        runtime: Option<Arc<RuntimePaths>>,
        limits: WorkspaceChangesLimits,
    ) -> Self {
        Self {
            cwd: cwd.into(),
            runtime,
            limits,
            state: AsyncMutex::new(RecorderState {
                active: None,
                git_resolved: false,
                git: None,
            }),
            scratch: Mutex::new(None),
        }
    }

    fn scratch_dir(&self) -> Result<PathBuf, String> {
        let mut guard = self.scratch.lock().expect("workspace changes scratch lock");
        if let Some(dir) = guard.as_ref() {
            return Ok(dir.clone());
        }
        let dir = std::env::temp_dir().join(format!(
            "xgrass-workspace-changes-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir)
            .map_err(|error| format!("create {}: {error}", dir.display()))?;
        *guard = Some(dir.clone());
        Ok(dir)
    }

    /// Open a turn: locate the repository (when git is available) and take the
    /// turn-start snapshot. Any other open turn is replaced.
    pub async fn start_turn(&self, turn: u64) {
        let mut state = self.state.lock().await;
        let canonical_cwd = canonical_path(&self.cwd);
        if !state.git_resolved {
            let resolved = resolve_git(self.runtime.as_deref());
            if resolved.is_none() {
                tracing::info!(
                    "workspace-changes: git is unavailable; only file-tool edits are summarized"
                );
            }
            state.git = resolved.map(|executable| {
                GitRunner::new(
                    executable,
                    self.limits.timeout,
                    self.limits.output_max_bytes,
                )
            });
            state.git_resolved = true;
        }
        let git = state.git.clone();
        let mut active = ActiveTurn {
            turn,
            cwd_raw: self.cwd.clone(),
            canonical_cwd: canonical_cwd.clone(),
            home: home_dir(),
            temporary_roots: temporary_roots(),
            repo: None,
            baseline_tree: None,
            snapshot_failed: false,
            captures: HashMap::new(),
        };
        if let Some(git) = git {
            match self.scratch_dir() {
                Ok(scratch) => {
                    match locate_git_workspace(&git, &canonical_cwd, &scratch).await {
                        Ok(Some(workspace)) => {
                            match snapshot_tree(&git, &workspace).await {
                                Ok(tree) => {
                                    active.baseline_tree = Some(tree);
                                    active.repo = Some(RepoState { workspace });
                                }
                                Err(error) => {
                                    tracing::warn!(
                                        "workspace-changes: baseline snapshot failed: {error}"
                                    );
                                    active.snapshot_failed = true;
                                }
                            }
                        }
                        Ok(None) => {}
                        Err(error) => {
                            tracing::warn!(
                                "workspace-changes: locate git workspace failed: {error}"
                            );
                            active.snapshot_failed = true;
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!("workspace-changes: scratch directory failed: {error}");
                    active.snapshot_failed = true;
                }
            }
        }
        state.active = Some(active);
    }

    /// Capture the content of each absolute path before a file tool mutates
    /// it. Only the first capture of a path in this turn is kept.
    pub async fn capture_paths(&self, paths: &[PathBuf]) {
        let mut state = self.state.lock().await;
        let max_bytes = self.limits.max_file_bytes;
        let Some(active) = state.active.as_mut() else {
            return;
        };
        if active.snapshot_failed {
            return;
        }
        for path in paths {
            let absolute = canonical_path(path);
            if active.captures.contains_key(&absolute) {
                continue;
            }
            if let Some(capture) = Capture::read(&absolute, max_bytes) {
                active.captures.insert(absolute, capture);
            }
        }
    }

    /// Close a turn, diff it and return its summary. `None` when nothing
    /// changed, the turn is not the active one, or the snapshot failed.
    pub async fn finish_turn(&self, turn: u64) -> Option<WorkspaceChangesSummary> {
        let mut state = self.state.lock().await;
        if state.active.as_ref().map(|active| active.turn) != Some(turn) {
            return None;
        }
        let active = state.active.take()?;
        match record_turn(&self.limits, &state, active).await {
            Ok(summary) => summary,
            Err(error) => {
                tracing::warn!("workspace-changes: record turn failed: {error}");
                None
            }
        }
    }
}

async fn record_turn(
    limits: &WorkspaceChangesLimits,
    state: &RecorderState,
    active: ActiveTurn,
) -> Result<Option<WorkspaceChangesSummary>, String> {
    if active.snapshot_failed {
        return Ok(None);
    }
    let git = state.git.clone();
    let mut listed: HashMap<PathBuf, WorkspaceChangedFile> = HashMap::new();
    let mut snapshot: Option<WorkspaceSnapshot> = None;
    let root = active
        .repo
        .as_ref()
        .map(|repo| repo.workspace.root.clone())
        .unwrap_or_else(|| active.canonical_cwd.clone());

    if let Some(repo) = active.repo.as_ref() {
        let git = git
            .as_ref()
            .ok_or_else(|| "git runner missing for located repository".to_string())?;
        let before = active
            .baseline_tree
            .as_deref()
            .ok_or_else(|| "baseline tree missing for located repository".to_string())?;
        let after = snapshot_tree(git, &repo.workspace).await?;
        snapshot = Some(WorkspaceSnapshot {
            before: before.to_string(),
            after: after.clone(),
        });
        for entry in diff_trees(git, &repo.workspace, before, &after).await? {
            let absolute = canonical_path(&repo.workspace.root.join(&entry.path));
            let file = build_git_file(
                git,
                repo,
                &active,
                limits.max_file_bytes,
                before,
                &after,
                &entry,
            )
            .await?;
            listed.insert(absolute, file);
        }
    }

    let loose: Vec<PathBuf> = active
        .captures
        .keys()
        .filter(|path| !listed.contains_key(*path))
        .cloned()
        .collect();
    let uncovered = uncovered_captures(&active, &root, git.as_ref(), &loose).await?;
    for path in uncovered {
        let Some(before) = active.captures.get(&path).cloned() else {
            continue;
        };
        let Some(after) = Capture::read(&path, limits.max_file_bytes) else {
            continue;
        };
        if before.same(&after) {
            continue;
        }
        let file = build_capture_file(&active, &root, &path, &before, &after);
        listed.insert(path, file);
    }

    let mut sorted: Vec<WorkspaceChangedFile> = listed.into_values().collect();
    sorted.sort_by(|left, right| left.display.cmp(&right.display));
    if sorted.is_empty() {
        return Ok(None);
    }
    let total = sorted.len();
    let added: u64 = sorted.iter().map(|file| file.added).sum();
    let deleted: u64 = sorted.iter().map(|file| file.deleted).sum();
    let files: Vec<WorkspaceChangedFile> = sorted.into_iter().take(limits.max_files).collect();
    Ok(Some(WorkspaceChangesSummary {
        turn: active.turn,
        cwd: active.cwd_raw.to_string_lossy().into_owned(),
        files,
        total,
        added,
        deleted,
        snapshot,
    }))
}

/// Decide which captured paths the git snapshot did not already cover.
async fn uncovered_captures(
    active: &ActiveTurn,
    root: &Path,
    git: Option<&GitRunner>,
    captured: &[PathBuf],
) -> Result<Vec<PathBuf>, String> {
    let mut uncovered = Vec::new();
    let Some(repo) = active.repo.as_ref() else {
        for path in captured {
            if is_inside(root, path) || !is_temporary_path(path, &active.temporary_roots) {
                uncovered.push(path.clone());
            }
        }
        return Ok(uncovered);
    };
    let git = git.ok_or_else(|| "git runner missing".to_string())?;
    let mut inside_root = Vec::new();
    for path in captured {
        if is_inside(&repo.workspace.root, path) {
            inside_root.push(path.clone());
        } else if !is_temporary_path(path, &active.temporary_roots) {
            uncovered.push(path.clone());
        }
    }
    if inside_root.is_empty() {
        return Ok(uncovered);
    }
    let links = gitlink_paths(git, &repo.workspace).await?;
    let link_paths: Vec<PathBuf> = links
        .iter()
        .map(|link| repo.workspace.root.join(link))
        .collect();
    let mut in_workspace = Vec::new();
    for path in inside_root {
        if link_paths.iter().any(|link| is_inside(link, &path)) {
            continue;
        }
        in_workspace.push(path);
    }
    if in_workspace.is_empty() {
        return Ok(uncovered);
    }
    let relative: Vec<String> = in_workspace
        .iter()
        .map(|path| to_posix(&relative_path(&repo.workspace.root, path)))
        .collect();
    let ignored: HashSet<String> = ignored_paths(git, &repo.workspace, &relative)
        .await?
        .into_iter()
        .collect();
    for path in in_workspace {
        let rel = to_posix(&relative_path(&repo.workspace.root, &path));
        if ignored.contains(&rel) {
            uncovered.push(path);
        }
    }
    Ok(uncovered)
}

async fn build_git_file(
    git: &GitRunner,
    repo: &RepoState,
    active: &ActiveTurn,
    max_file_bytes: usize,
    before_tree: &str,
    after_tree: &str,
    entry: &NumstatEntry,
) -> Result<WorkspaceChangedFile, String> {
    let absolute = canonical_path(&repo.workspace.root.join(&entry.path));
    if entry.binary {
        return Ok(changed_file(
            active,
            &repo.workspace.root,
            &absolute,
            0,
            0,
            true,
            false,
            Some(WorkspaceFileDiff {
                kind: "binary".into(),
                before: true,
                after: true,
                ..Default::default()
            }),
        ));
    }
    let before_path = entry.old_path.as_deref().unwrap_or(&entry.path);
    let before_blob = tree_blob(git, &repo.workspace, before_tree, before_path).await?;
    let after_blob = tree_blob(git, &repo.workspace, after_tree, &entry.path).await?;
    let before_exists = before_blob.is_some();
    let after_exists = after_blob.is_some();
    let oversized = before_blob
        .as_ref()
        .is_some_and(|blob| blob.size > max_file_bytes as u64)
        || after_blob
            .as_ref()
            .is_some_and(|blob| blob.size > max_file_bytes as u64);
    if oversized {
        return Ok(changed_file(
            active,
            &repo.workspace.root,
            &absolute,
            0,
            0,
            false,
            true,
            Some(WorkspaceFileDiff {
                kind: "oversized".into(),
                before: before_exists,
                after: after_exists,
                ..Default::default()
            }),
        ));
    }
    let mut before_bytes = None;
    if let Some(blob) = before_blob {
        before_bytes = Some(blob_bytes(git, &repo.workspace, &blob.oid).await?);
    }
    let mut after_bytes = None;
    if let Some(blob) = after_blob {
        after_bytes = Some(blob_bytes(git, &repo.workspace, &blob.oid).await?);
    }
    let binary = before_bytes
        .as_deref()
        .is_some_and(is_binary_bytes)
        || after_bytes.as_deref().is_some_and(is_binary_bytes);
    if binary {
        return Ok(changed_file(
            active,
            &repo.workspace.root,
            &absolute,
            0,
            0,
            true,
            false,
            Some(WorkspaceFileDiff {
                kind: "binary".into(),
                before: before_exists,
                after: after_exists,
                ..Default::default()
            }),
        ));
    }
    let before_text = before_bytes
        .as_deref()
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned());
    let after_text = after_bytes
        .as_deref()
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned());
    let (diff, _) = text_diff(before_text.as_deref(), after_text.as_deref());
    Ok(changed_file(
        active,
        &repo.workspace.root,
        &absolute,
        entry.added,
        entry.deleted,
        false,
        false,
        Some(diff),
    ))
}

fn build_capture_file(
    active: &ActiveTurn,
    root: &Path,
    absolute: &Path,
    before: &Capture,
    after: &Capture,
) -> WorkspaceChangedFile {
    if before.is_oversized() || after.is_oversized() {
        return changed_file(
            active,
            root,
            absolute,
            0,
            0,
            false,
            true,
            Some(WorkspaceFileDiff {
                kind: "oversized".into(),
                before: before.existed(),
                after: after.existed(),
                ..Default::default()
            }),
        );
    }
    if before.is_binary() || after.is_binary() {
        return changed_file(
            active,
            root,
            absolute,
            0,
            0,
            true,
            false,
            Some(WorkspaceFileDiff {
                kind: "binary".into(),
                before: before.existed(),
                after: after.existed(),
                ..Default::default()
            }),
        );
    }
    let before_text = before.text();
    let after_text = after.text();
    let (diff, comparison) = text_diff(before_text.as_deref(), after_text.as_deref());
    changed_file(
        active,
        root,
        absolute,
        comparison.added,
        comparison.deleted,
        false,
        false,
        Some(diff),
    )
}

#[allow(clippy::too_many_arguments)]
fn changed_file(
    active: &ActiveTurn,
    root: &Path,
    absolute: &Path,
    added: u64,
    deleted: u64,
    binary: bool,
    oversized: bool,
    diff: Option<WorkspaceFileDiff>,
) -> WorkspaceChangedFile {
    WorkspaceChangedFile {
        path: durable_path_of(absolute, &active.canonical_cwd),
        display: display_path_of(absolute, &active.canonical_cwd, root, active.home.as_deref()),
        added,
        deleted,
        binary,
        oversized,
        diff,
    }
}

/// Tool gate that captures `write` / `edit` / `apply_patch` targets before the
/// tool changes them.
pub struct WorkspaceChangesGate {
    recorder: Arc<TurnRecorder>,
}

impl WorkspaceChangesGate {
    pub fn new(recorder: Arc<TurnRecorder>) -> Self {
        Self { recorder }
    }
}

#[async_trait]
impl ToolGate for WorkspaceChangesGate {
    async fn before(
        &self,
        ctx: &ToolContext,
        call: &ToolCallRequest,
        arguments: &mut Value,
    ) -> Result<(), ToolOutcome> {
        let paths: Vec<String> = match call.name.as_str() {
            "write" | "edit" => arguments
                .get("file_path")
                .and_then(Value::as_str)
                .map(|path| vec![path.to_string()])
                .unwrap_or_default(),
            "apply_patch" => arguments
                .get("input")
                .and_then(Value::as_str)
                .and_then(|input| crate::tools::fs::patch_paths(input).ok())
                .unwrap_or_default(),
            _ => return Ok(()),
        };
        if paths.is_empty() {
            return Ok(());
        }
        let absolute: Vec<PathBuf> = paths
            .into_iter()
            .filter(|path| !path.trim().is_empty())
            .map(|path| ctx.host.absolute_path(&path))
            .collect();
        if !absolute.is_empty() {
            self.recorder.capture_paths(&absolute).await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{StdHostFs, StdHostShell};
    use crate::session::{Session, SessionHeader, SessionStoreConfig};
    use crate::tool::ToolPipeline;
    use crate::tools::fs::{ApplyPatchTool, WriteTool};
    use serde_json::json;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xgrass-workspace-changes-{name}-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    async fn disable_git(recorder: &TurnRecorder) {
        let mut state = recorder.state.lock().await;
        state.git_resolved = true;
        state.git = None;
    }

    fn tool_context(root: &Path) -> ToolContext {
        ToolContext {
            call_id: "c1".into(),
            cwd: root.to_path_buf(),
            host: Arc::new(StdHostFs::new(root)),
            shell: Arc::new(StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        }
    }

    async fn execute_tool(
        pipeline: &ToolPipeline,
        ctx: &ToolContext,
        name: &str,
        args: Value,
    ) -> ToolOutcome {
        pipeline
            .execute(
                ctx,
                &ToolCallRequest {
                    id: "c1".into(),
                    name: name.into(),
                    arguments: args.to_string(),
                },
            )
            .await
    }

    #[tokio::test]
    async fn without_git_a_new_file_lists_with_captured_counts() {
        let root = temp_dir("no-git");
        let recorder = Arc::new(TurnRecorder::new(&root, None));
        disable_git(&recorder).await;
        let mut pipeline = ToolPipeline::new();
        pipeline.register(Arc::new(WriteTool));
        pipeline.add_gate(Arc::new(WorkspaceChangesGate::new(recorder.clone())));
        recorder.start_turn(1).await;
        let outcome = execute_tool(
            &pipeline,
            &tool_context(&root),
            "write",
            json!({ "file_path": "a.txt", "content": "one\ntwo\n" }),
        )
        .await;
        assert!(!outcome.is_error, "{:?}", outcome.error);
        let summary = recorder.finish_turn(1).await.expect("summary");
        assert_eq!(summary.turn, 1);
        assert_eq!(summary.total, 1);
        assert_eq!(summary.added, 2);
        assert_eq!(summary.deleted, 0);
        let file = &summary.files[0];
        assert_eq!(file.path, "a.txt");
        assert_eq!(file.display, "a.txt");
        assert_eq!(file.diff.as_ref().unwrap().kind, "text");
        assert!(!file.diff.as_ref().unwrap().before);
        assert!(file.diff.as_ref().unwrap().after);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn apply_patch_lists_every_touched_file_without_git() {
        let root = temp_dir("patch");
        let recorder = Arc::new(TurnRecorder::new(&root, None));
        disable_git(&recorder).await;
        let mut pipeline = ToolPipeline::new();
        pipeline.register(Arc::new(ApplyPatchTool));
        pipeline.add_gate(Arc::new(WorkspaceChangesGate::new(recorder.clone())));
        recorder.start_turn(2).await;
        let patch = "*** Begin Patch\n*** Add File: one.txt\n+hello\n+world\n*** Add File: two.txt\n+second\n*** End Patch";
        let outcome = execute_tool(
            &pipeline,
            &tool_context(&root),
            "apply_patch",
            json!({ "input": patch }),
        )
        .await;
        assert!(!outcome.is_error, "{:?}", outcome.error);
        let summary = recorder.finish_turn(2).await.expect("summary");
        assert_eq!(summary.total, 2);
        assert_eq!(summary.files.len(), 2);
        let displays: Vec<&str> = summary.files.iter().map(|f| f.display.as_str()).collect();
        assert_eq!(displays, vec!["one.txt", "two.txt"]);
        assert_eq!(summary.added, 3);
        assert_eq!(summary.deleted, 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn an_empty_turn_produces_no_summary() {
        let root = temp_dir("empty");
        let recorder = Arc::new(TurnRecorder::new(&root, None));
        disable_git(&recorder).await;
        recorder.start_turn(3).await;
        assert!(recorder.finish_turn(3).await.is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_git_repository_lists_untracked_writes_through_diff_tree() {
        let Some(git_exe) = resolve_git(None) else {
            return;
        };
        let root = temp_dir("git");
        let status = std::process::Command::new(&git_exe)
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .unwrap();
        assert!(status.success());
        let recorder = Arc::new(TurnRecorder::new(&root, None));
        let mut pipeline = ToolPipeline::new();
        pipeline.register(Arc::new(WriteTool));
        pipeline.add_gate(Arc::new(WorkspaceChangesGate::new(recorder.clone())));
        recorder.start_turn(1).await;
        let outcome = execute_tool(
            &pipeline,
            &tool_context(&root),
            "write",
            json!({ "file_path": "tank.html", "content": "<h1>tank</h1>\nsecond\n" }),
        )
        .await;
        assert!(!outcome.is_error, "{:?}", outcome.error);
        let summary = recorder.finish_turn(1).await.expect("summary");
        assert_eq!(summary.total, 1);
        assert_eq!(summary.files[0].path, "tank.html");
        assert_eq!(summary.files[0].display, "tank.html");
        assert_eq!(summary.files[0].added, 2);
        assert_eq!(summary.files[0].deleted, 0);
        assert!(summary.snapshot.is_some());
        // The repository index must not gain the untracked file.
        let status = std::process::Command::new(&git_exe)
            .args(["status", "--porcelain"])
            .current_dir(&root)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&status.stdout);
        assert!(text.contains("?? tank.html"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn merge_session_events_replaces_earlier_paths_and_recomputes_totals() {
        let root = temp_dir("merge");
        let store = SessionStoreConfig::new(root.join("sessions"));
        let session = Session::create(store, SessionHeader::new("s1", None)).unwrap();
        let events = vec![
            crate::session::SessionEvent {
                kind: "workspace/changes".into(),
                seq: 0,
                time: 1,
                data: serde_json::to_value(WorkspaceChangesSummary {
                    turn: 1,
                    cwd: "/work".into(),
                    files: vec![WorkspaceChangedFile {
                        path: "a.txt".into(),
                        display: "a.txt".into(),
                        added: 1,
                        deleted: 0,
                        ..Default::default()
                    }],
                    total: 1,
                    added: 1,
                    deleted: 0,
                    snapshot: None,
                })
                .unwrap(),
                ignorable: None,
                surface_op: None,
                source_event_seqs: None,
            },
            crate::session::SessionEvent {
                kind: "workspace/changes".into(),
                seq: 1,
                time: 2,
                data: serde_json::to_value(WorkspaceChangesSummary {
                    turn: 2,
                    cwd: "/work".into(),
                    files: vec![WorkspaceChangedFile {
                        path: "a.txt".into(),
                        display: "a.txt".into(),
                        added: 4,
                        deleted: 2,
                        ..Default::default()
                    }],
                    total: 1,
                    added: 4,
                    deleted: 2,
                    snapshot: None,
                })
                .unwrap(),
                ignorable: None,
                surface_op: None,
                source_event_seqs: None,
            },
        ];
        drop(session);
        let merged = crate::workspace_changes::merge_session_events(&events).unwrap();
        assert_eq!(merged.total, 1);
        assert_eq!(merged.files[0].added, 4);
        assert_eq!(merged.added, 4);
        assert_eq!(merged.deleted, 2);
        let _ = std::fs::remove_dir_all(&root);
    }
}
