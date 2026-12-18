//! Git working-tree snapshots, tree diffs, and ignore checks run through a
//! bounded subprocess. Snapshots write objects and a scratch index into a
//! private directory; the repository's own index, worktree, refs and object
//! store are never modified.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use crate::host::RuntimePaths;

use super::paths::{canonical_path, is_inside, relative_path, to_posix};

/// Milliseconds a git child gets to finish before the turn's record is
/// abandoned.
pub const DEFAULT_GIT_TIMEOUT: Duration = Duration::from_secs(3);
/// In-memory stdout cap for one git command.
pub const DEFAULT_OUTPUT_MAX_BYTES: usize = 8 * 1024 * 1024;
/// Retained stderr tail for diagnostics.
const STDERR_TAIL_BYTES: usize = 16 * 1024;

/// One settled git command result. A nonzero exit is data, not an error.
#[derive(Clone, Debug)]
pub struct GitOutput {
    pub exit_code: i32,
    pub stdout: Vec<u8>,
    pub stderr: String,
    pub truncated: bool,
}

impl GitOutput {
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
}

/// Bounded git subprocess runner.
#[derive(Clone, Debug)]
pub struct GitRunner {
    pub executable: PathBuf,
    pub timeout: Duration,
    pub output_max_bytes: usize,
}

impl GitRunner {
    pub fn new(executable: PathBuf, timeout: Duration, output_max_bytes: usize) -> Self {
        Self {
            executable,
            timeout,
            output_max_bytes,
        }
    }

    /// Run `git <args>` to completion with scrubbed environment, timeout and
    /// bounded output. Returns `Err` on timeout or spawn failure.
    pub async fn run(
        &self,
        args: &[&str],
        cwd: &Path,
        envs: &[(String, String)],
        stdin: Option<&[u8]>,
    ) -> Result<GitOutput, String> {
        let mut command = tokio::process::Command::new(&self.executable);
        command
            .args(args)
            .current_dir(cwd)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("GIT_CONFIG_COUNT", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("LC_ALL", "C")
            .envs(envs.iter().cloned())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = command
            .spawn()
            .map_err(|error| format!("spawn git {}: {error}", self.executable.display()))?;
        if let Some(bytes) = stdin {
            if let Some(mut handle) = child.stdin.take() {
                use tokio::io::AsyncWriteExt;
                if let Err(error) = handle.write_all(bytes).await {
                    let _ = child.kill().await;
                    return Err(format!("write git stdin: {error}"));
                }
            }
        }
        let output = match tokio::time::timeout(self.timeout, child.wait_with_output()).await {
            Ok(Ok(output)) => output,
            Ok(Err(error)) => return Err(format!("wait for git: {error}")),
            Err(_) => {
                return Err(format!(
                    "git {} timed out after {}ms",
                    args.join(" "),
                    self.timeout.as_millis()
                ))
            }
        };
        let mut stdout = output.stdout;
        let truncated = stdout.len() > self.output_max_bytes;
        if truncated {
            stdout.truncate(self.output_max_bytes);
        }
        let stderr_bytes = output.stderr;
        let stderr = if stderr_bytes.len() > STDERR_TAIL_BYTES {
            String::from_utf8_lossy(&stderr_bytes[stderr_bytes.len() - STDERR_TAIL_BYTES..])
                .into_owned()
        } else {
            String::from_utf8_lossy(&stderr_bytes).into_owned()
        };
        Ok(GitOutput {
            exit_code: output.status.code().unwrap_or(-1),
            stdout,
            stderr,
            truncated,
        })
    }
}

fn ok(result: GitOutput, what: &str) -> Result<GitOutput, String> {
    if result.exit_code != 0 {
        return Err(format!("{what} failed: {}", result.stderr.trim()));
    }
    Ok(result)
}

/// The repository enclosing a working directory and the private directory its
/// snapshots write to.
#[derive(Clone, Debug)]
pub struct GitWorkspace {
    /// Repository top-level directory; diff paths are relative to it.
    pub root: PathBuf,
    /// Absolute git directory holding the repository's index.
    pub git_dir: PathBuf,
    /// Private directory holding the snapshot object store and scratch indexes.
    pub scratch: PathBuf,
    /// Environment that routes writes to the private store and reads through
    /// the repository's store.
    pub env: Vec<(String, String)>,
    /// Work-tree paths a snapshot must skip (the private directory when it lies
    /// inside the worktree).
    pub excludes: Vec<String>,
}

fn git_exe_name() -> &'static str {
    if cfg!(windows) {
        "git.exe"
    } else {
        "git"
    }
}

fn candidate_in_dir(dir: &Path) -> Option<PathBuf> {
    let name = git_exe_name();
    for candidate in [
        dir.join(name),
        dir.join("bin").join(name),
        dir.join("cmd").join(name),
    ] {
        if candidate.is_file() {
            if is_xcode_stub(&candidate) {
                return None;
            }
            return Some(candidate);
        }
    }
    None
}

/// macOS ships `/usr/bin/git` as a shim that pops an Xcode installer dialog.
/// Treat it as absent unless developer tools are selected; the app bundles
/// its own git before ever looking at the system PATH.
fn is_xcode_stub(path: &Path) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    if path != Path::new("/usr/bin/git") {
        return false;
    }
    std::process::Command::new("/usr/bin/xcode-select")
        .arg("-p")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| !status.success())
        .unwrap_or(true)
}

/// Resolve git in order: the app runtime's PATH entries, then the system PATH.
pub fn resolve_git(runtime: Option<&RuntimePaths>) -> Option<PathBuf> {
    if let Some(runtime) = runtime {
        for dir in &runtime.bin_dirs {
            if let Some(found) = candidate_in_dir(dir) {
                return Some(found);
            }
        }
    }
    let path = std::env::var_os("PATH").or_else(|| std::env::var_os("Path"))?;
    for dir in std::env::split_paths(&path) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        if let Some(found) = candidate_in_dir(&dir) {
            return Some(found);
        }
    }
    None
}

/// Locate the repository enclosing `cwd` and prepare its private scratch
/// object store. Returns `Ok(None)` when `cwd` is outside any repository.
pub async fn locate_git_workspace(
    git: &GitRunner,
    cwd: &Path,
    scratch_root: &Path,
) -> Result<Option<GitWorkspace>, String> {
    let found = git
        .run(
            &[
                "rev-parse",
                "--show-toplevel",
                "--absolute-git-dir",
                "--git-path",
                "objects",
            ],
            cwd,
            &[],
            None,
        )
        .await?;
    if found.exit_code == 128
        && found
            .stderr
            .to_ascii_lowercase()
            .contains("not a git repository")
    {
        return Ok(None);
    }
    let found = ok(found, "git rev-parse")?;
    let text = found.stdout_text();
    let lines: Vec<&str> = text
        .lines()
        .map(|line| line.trim_end_matches('\r'))
        .collect();
    if lines.len() < 3 {
        return Err(format!(
            "git rev-parse returned unexpected output: {text:?}"
        ));
    }
    let resolve = |raw: &str| -> PathBuf {
        let path = Path::new(raw);
        let joined = if path.is_absolute() {
            path.to_path_buf()
        } else {
            cwd.join(path)
        };
        canonical_path(&joined)
    };
    let root = resolve(lines[0]);
    let git_dir = resolve(lines[1]);
    let repository_objects = resolve(lines[2]);
    let scratch = canonical_path(scratch_root);
    let objects = scratch.join("objects");
    std::fs::create_dir_all(&objects)
        .map_err(|error| format!("create {}: {error}", objects.display()))?;
    let excludes = if is_inside(&root, &scratch) {
        vec![to_posix(&relative_path(&root, &scratch))]
    } else {
        Vec::new()
    };
    let env = vec![
        (
            "GIT_OBJECT_DIRECTORY".to_string(),
            objects.to_string_lossy().into_owned(),
        ),
        (
            "GIT_ALTERNATE_OBJECT_DIRECTORIES".to_string(),
            repository_objects.to_string_lossy().into_owned(),
        ),
    ];
    Ok(Some(GitWorkspace {
        root,
        git_dir,
        scratch,
        env,
        excludes,
    }))
}

/// Write the complete worktree (untracked and modified files, excluding
/// ignored paths) as a tree object through a scratch index seeded from the
/// repository's own index. The repository's index, objects, worktree and refs
/// stay untouched.
pub async fn snapshot_tree(git: &GitRunner, workspace: &GitWorkspace) -> Result<String, String> {
    let index_path = workspace
        .scratch
        .join(format!("index-{}", uuid::Uuid::new_v4()));
    let repo_index = workspace.git_dir.join("index");
    if repo_index.is_file() {
        std::fs::copy(&repo_index, &index_path)
            .map_err(|error| format!("copy git index: {error}"))?;
    }
    let result = snapshot_tree_with_index(git, workspace, &index_path).await;
    let _ = std::fs::remove_file(&index_path);
    result
}

async fn snapshot_tree_with_index(
    git: &GitRunner,
    workspace: &GitWorkspace,
    index_path: &Path,
) -> Result<String, String> {
    let mut env = workspace.env.clone();
    env.push((
        "GIT_INDEX_FILE".to_string(),
        index_path.to_string_lossy().into_owned(),
    ));
    let mut args: Vec<String> = vec!["add".into(), "--all".into(), "--ignore-errors".into()];
    if !workspace.excludes.is_empty() {
        args.push("--".into());
        args.push(".".into());
        for exclude in &workspace.excludes {
            args.push(format!(":(exclude){exclude}"));
        }
    }
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let added = git.run(&arg_refs, &workspace.root, &env, None).await?;
    // `--ignore-errors` skips unreadable files and reports exit 1 while still
    // producing a complete index.
    if added.exit_code != 0 && added.exit_code != 1 {
        return Err(format!(
            "git add in {} failed: {}",
            workspace.root.display(),
            added.stderr.trim()
        ));
    }
    let tree = ok(
        git.run(&["write-tree"], &workspace.root, &env, None)
            .await?,
        "git write-tree",
    )?;
    let tree = tree.stdout_text().trim().to_string();
    if tree.is_empty() || tree.lines().any(|line| line.contains(' ')) {
        return Err(format!("git write-tree returned invalid tree id: {tree:?}"));
    }
    Ok(tree)
}

/// A blob one snapshot tree holds at a path.
#[derive(Clone, Debug)]
pub struct TreeBlob {
    pub oid: String,
    pub size: u64,
}

/// The blob a snapshot tree holds at one path, or `None` when absent or not a
/// blob (directory / gitlink).
pub async fn tree_blob(
    git: &GitRunner,
    workspace: &GitWorkspace,
    tree: &str,
    path: &str,
) -> Result<Option<TreeBlob>, String> {
    let mut env = workspace.env.clone();
    env.push(("GIT_LITERAL_PATHSPECS".into(), "1".into()));
    let result = ok(
        git.run(
            &["ls-tree", "-z", "-l", tree, "--", path],
            &workspace.root,
            &env,
            None,
        )
        .await?,
        "git ls-tree",
    )?;
    let text = result.stdout_text();
    let entry = text.split('\0').next().unwrap_or("");
    let (meta, _) = match entry.split_once('\t') {
        Some(parts) => parts,
        None => return Ok(None),
    };
    let fields: Vec<&str> = meta.split_whitespace().collect();
    if fields.len() < 4 || fields[1] != "blob" {
        return Ok(None);
    }
    let size = fields[3]
        .parse::<u64>()
        .map_err(|_| format!("git ls-tree size: {}", fields[3]))?;
    Ok(Some(TreeBlob {
        oid: fields[2].to_string(),
        size,
    }))
}

/// Read one blob's raw bytes.
pub async fn blob_bytes(
    git: &GitRunner,
    workspace: &GitWorkspace,
    oid: &str,
) -> Result<Vec<u8>, String> {
    let result = ok(
        git.run(
            &["cat-file", "blob", oid],
            &workspace.root,
            &workspace.env,
            None,
        )
        .await?,
        "git cat-file",
    )?;
    if result.truncated {
        return Err(format!("blob {oid} exceeded the configured output cap"));
    }
    Ok(result.stdout)
}

/// One `--numstat` record; paths are slash-separated relative to the
/// repository root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumstatEntry {
    pub path: String,
    pub old_path: Option<String>,
    pub added: u64,
    pub deleted: u64,
    pub binary: bool,
}

/// Parse NUL-terminated `git diff-tree -r -M -z --numstat` output.
pub fn parse_numstat(output: &str) -> Result<Vec<NumstatEntry>, String> {
    if !output.ends_with('\0') {
        return Err("numstat output is not NUL-terminated".into());
    }
    let mut queue: Vec<&str> = output.split('\0').collect();
    queue.pop();
    let mut entries = Vec::new();
    let mut index = 0usize;
    while index < queue.len() {
        let record = queue[index];
        index += 1;
        let first = record
            .find('\t')
            .ok_or_else(|| format!("malformed numstat record: {record}"))?;
        let second = record[first + 1..]
            .find('\t')
            .map(|offset| first + 1 + offset)
            .ok_or_else(|| format!("malformed numstat record: {record}"))?;
        let added = &record[..first];
        let deleted = &record[first + 1..second];
        let path = &record[second + 1..];
        let (target, old_path) = if path.is_empty() {
            if index + 1 >= queue.len() {
                return Err("malformed numstat rename record".into());
            }
            let old = queue[index];
            let new = queue[index + 1];
            index += 2;
            (new.to_string(), Some(old.to_string()))
        } else {
            (path.to_string(), None)
        };
        let binary = added == "-";
        let added = if binary {
            0
        } else {
            added
                .parse::<u64>()
                .map_err(|_| format!("malformed numstat added count: {added}"))?
        };
        let deleted = if binary {
            0
        } else {
            deleted
                .parse::<u64>()
                .map_err(|_| format!("malformed numstat deleted count: {deleted}"))?
        };
        entries.push(NumstatEntry {
            path: target,
            old_path,
            added,
            deleted,
            binary,
        });
    }
    Ok(entries)
}

/// Per-file line counts between two snapshot trees, with renames detected.
pub async fn diff_trees(
    git: &GitRunner,
    workspace: &GitWorkspace,
    before: &str,
    after: &str,
) -> Result<Vec<NumstatEntry>, String> {
    if before == after {
        return Ok(Vec::new());
    }
    let result = ok(
        git.run(
            &["diff-tree", "-r", "-M", "-z", "--numstat", before, after],
            &workspace.root,
            &workspace.env,
            None,
        )
        .await?,
        "git diff-tree",
    )?;
    if result.truncated {
        return Err("git diff-tree output exceeded the configured cap".into());
    }
    parse_numstat(&result.stdout_text())
}

/// Work-tree directories the index records as gitlinks (nested repositories /
/// submodules), slash-separated relative to the repository root.
pub async fn gitlink_paths(
    git: &GitRunner,
    workspace: &GitWorkspace,
) -> Result<Vec<String>, String> {
    let result = ok(
        git.run(
            &["ls-files", "-z", "--stage"],
            &workspace.root,
            &workspace.env,
            None,
        )
        .await?,
        "git ls-files",
    )?;
    let mut links = Vec::new();
    for entry in result.stdout_text().split('\0') {
        if entry.starts_with("160000 ") {
            if let Some((_, path)) = entry.split_once('\t') {
                links.push(path.to_string());
            }
        }
    }
    Ok(links)
}

/// The subset of work-tree paths the repository ignores. Tracked files are
/// never reported.
pub async fn ignored_paths(
    git: &GitRunner,
    workspace: &GitWorkspace,
    paths: &[String],
) -> Result<Vec<String>, String> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let mut input = String::new();
    for path in paths {
        input.push_str(path);
        input.push('\0');
    }
    let result = git
        .run(
            &["check-ignore", "-z", "--stdin"],
            &workspace.root,
            &workspace.env,
            Some(input.as_bytes()),
        )
        .await?;
    if result.exit_code == 1 {
        return Ok(Vec::new());
    }
    let result = ok(result, "git check-ignore")?;
    Ok(result
        .stdout_text()
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_string)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::super::paths::strip_verbatim;
    use super::*;

    #[test]
    fn parse_numstat_reads_changes_renames_and_binaries() {
        let entries =
            parse_numstat("3\t1\ta.txt\0-\t-\tb.png\00\t0\t\0old.txt\0new.txt\0").unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].path, "a.txt");
        assert_eq!((entries[0].added, entries[0].deleted), (3, 1));
        assert!(entries[1].binary);
        assert_eq!(entries[2].path, "new.txt");
        assert_eq!(entries[2].old_path.as_deref(), Some("old.txt"));
    }

    #[test]
    fn strip_verbatim_keeps_paths_plain() {
        let path = Path::new(r"\\?\C:\work\a.txt");
        assert_eq!(strip_verbatim(path), PathBuf::from(r"C:\work\a.txt"));
    }
}
