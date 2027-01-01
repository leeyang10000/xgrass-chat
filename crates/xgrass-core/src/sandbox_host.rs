//! Sandbox-backed `HostFs` / `HostShell` implementation.
//!
//! This is the harness-facing execution environment. File mutations pass the
//! sandbox fence; shell commands run under
//! the kernel confinement (or the plain OS shell in `danger-full-access`).
//! Sandbox escalation is bound to one tool-call id and never expires on a
//! timer, so a long job cannot silently lose its approved bypass.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use xgrass_harness::host::{
    AppendFile, ExecutionError, ExecutionErrorCode, FileError, FileErrorCode, FileInfo, HostFs,
    HostShell, RuntimePaths, ShellExecOptions, ShellOutput, ShellOverride, StdHostShell,
    HOST_PRIVATE_ENV,
};
use xgrass_sandbox::{
    canonical_key, is_path_under, CommandSpec, ExecError, ExecErrorKind, Sandbox,
};

/// Sandbox-backed host used by harness tools and PTYs.
pub struct SandboxedEnv {
    cwd: PathBuf,
    sandbox: Sandbox,
    shell: StdHostShell,
    temp_root: PathBuf,
    harness_temp: Mutex<HashSet<PathBuf>>,
    /// Approved tool-call ids; the set is cleared by `end_escalation`.
    escalations: Mutex<HashSet<String>>,
    runtime: Option<Arc<RuntimePaths>>,
    /// Embedded Android node root. When set, every read/write path must stay
    /// inside the workspace (or registered harness temp); node-private files
    /// (database, keys, certificates, settings) are unreachable and symlink
    /// escapes are rejected after canonicalization.
    mobile_root: Option<PathBuf>,
    mobile_workspace: Option<PathBuf>,
}

impl SandboxedEnv {
    /// Build a host for `cwd` under `sandbox`.
    pub fn new(cwd: impl Into<PathBuf>, sandbox: Sandbox) -> Self {
        let cwd = cwd.into();
        let temp_root = std::env::temp_dir().join(format!(
            "xgrass-harness-env-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        Self {
            cwd,
            sandbox,
            shell: StdHostShell::default(),
            temp_root,
            harness_temp: Mutex::new(HashSet::new()),
            escalations: Mutex::new(HashSet::new()),
            runtime: None,
            mobile_root: None,
            mobile_workspace: None,
        }
    }

    /// Expose the app-managed Python/Node runtime to shells and `read`.
    pub fn with_runtime(mut self, runtime: Arc<RuntimePaths>) -> Self {
        self.shell = StdHostShell::with_runtime(runtime.clone());
        self.runtime = Some(runtime);
        self
    }

    /// Restrict this host to an embedded Android node workspace.
    pub fn with_mobile_root(mut self, root: PathBuf) -> Self {
        let workspace = root.join("workspace");
        let canonical_root = root.canonicalize().unwrap_or(root);
        let canonical_workspace = workspace.canonicalize().unwrap_or(workspace);
        let tmp = canonical_root
            .join("tmp")
            .join(format!("xgrass-harness-env-{}", uuid::Uuid::new_v4()));
        self.temp_root = tmp;
        self.mobile_workspace = Some(canonical_workspace);
        self.mobile_root = Some(canonical_root);
        self
    }

    fn mobile_active(&self) -> bool {
        self.mobile_root.is_some()
    }

    fn mobile_denied(&self, path: &Path) -> FileError {
        FileError::new(
            FileErrorCode::PermissionDenied,
            "[mobile sandbox: access outside the node workspace is denied]",
        )
        .with_path(path.to_path_buf())
    }

    /// Resolve symlinks for the deepest existing ancestor so a symlink inside
    /// the workspace cannot point reads/writes at node-private files.
    fn resolve_for_mobile(&self, path: &Path) -> Option<PathBuf> {
        if path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
        {
            return None;
        }
        let mut current = path.to_path_buf();
        let mut tail: Vec<std::ffi::OsString> = Vec::new();
        loop {
            match std::fs::canonicalize(&current) {
                Ok(mut resolved) => {
                    for name in tail.iter().rev() {
                        resolved.push(name);
                    }
                    return Some(resolved);
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    let parent = current.parent()?.to_path_buf();
                    let name = current.file_name()?.to_os_string();
                    tail.push(name);
                    current = parent;
                }
                Err(_) => return None,
            }
        }
    }

    fn mobile_check(&self, path: &Path) -> Result<(), FileError> {
        let Some(workspace) = &self.mobile_workspace else {
            return Ok(());
        };
        let Some(resolved) = self.resolve_for_mobile(path) else {
            return Err(self.mobile_denied(path));
        };
        if is_path_under(&resolved, workspace) {
            return Ok(());
        }
        let key = canonical_key(&resolved);
        if self.is_harness_temp(&key) {
            return Ok(());
        }
        Err(self.mobile_denied(path))
    }

    /// The underlying sandbox.
    pub fn sandbox(&self) -> &Sandbox {
        &self.sandbox
    }

    /// Let one approved tool call bypass the sandbox until it finishes.
    pub fn begin_escalation(&self, tool_call_id: &str) {
        if self.mobile_active() {
            return;
        }
        self.escalations
            .lock()
            .expect("escalation lock")
            .insert(tool_call_id.to_string());
    }

    /// Clear the bypass for one finished tool call.
    pub fn end_escalation(&self, tool_call_id: &str) {
        self.escalations
            .lock()
            .expect("escalation lock")
            .remove(tool_call_id);
    }

    /// Whether any tool call currently holds an approved escalation.
    pub fn is_escalated(&self) -> bool {
        !self.escalations.lock().expect("escalation lock").is_empty()
    }

    fn fence(&self, path: &Path) -> Result<(), FileError> {
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.cwd.join(path)
        };
        if self.mobile_active() {
            self.mobile_check(&absolute)?;
        }
        let key = canonical_key(&absolute);
        if self.is_harness_temp(&key) || (!self.mobile_active() && self.is_escalated()) {
            return Ok(());
        }
        self.sandbox.check_write(&absolute).map_err(|_| {
            FileError::new(
                FileErrorCode::PermissionDenied,
                format!(
                    "[sandbox: file access denied under {} mode]",
                    self.sandbox.mode().as_str()
                ),
            )
            .with_path(absolute)
        })
    }

    fn register_harness_temp(&self, path: &Path) {
        let key = canonical_key(path);
        let mut registered = self.harness_temp.lock().expect("harness temp lock");
        if let Some(parent) = key.parent() {
            registered.insert(parent.to_path_buf());
        }
        registered.insert(key);
    }

    fn is_harness_temp(&self, key: &Path) -> bool {
        self.harness_temp
            .lock()
            .expect("harness temp lock")
            .iter()
            .any(|root| is_path_under(key, root))
    }

    fn map_exec_error(error: ExecError) -> ExecutionError {
        let code = match error.kind {
            ExecErrorKind::Unavailable | ExecErrorKind::RunnerFailed => {
                ExecutionErrorCode::ShellUnavailable
            }
            ExecErrorKind::Aborted => ExecutionErrorCode::Aborted,
            ExecErrorKind::Timeout => ExecutionErrorCode::Timeout,
            ExecErrorKind::Spawn => ExecutionErrorCode::SpawnError,
        };
        ExecutionError::new(code, error.message)
    }
}

/// A task-scoped view over a shared [`SandboxedEnv`].
///
/// Relative paths and a shell's default cwd resolve to `cwd` (the task
/// directory). Reads and writes may use any path under the shared workspace, so
/// tasks can revise each other's output in place; the sandbox fence still
/// denies writes outside the workspace (and every write in read-only mode).
pub struct CwdScopedHost {
    cwd: PathBuf,
    inner: Arc<SandboxedEnv>,
}

impl CwdScopedHost {
    /// Wrap `inner` so relative paths resolve under `cwd`.
    pub fn new(cwd: impl Into<PathBuf>, inner: Arc<SandboxedEnv>) -> Self {
        Self {
            cwd: cwd.into(),
            inner,
        }
    }

    /// The shared sandboxed host this view delegates to.
    pub fn inner(&self) -> &Arc<SandboxedEnv> {
        &self.inner
    }

    fn absolute(&self, path: &str) -> String {
        self.absolute_path(path).to_string_lossy().into_owned()
    }
}

#[async_trait]
impl HostFs for CwdScopedHost {
    fn cwd(&self) -> &Path {
        &self.cwd
    }

    fn native_file_path(&self, path: &str) -> PathBuf {
        self.inner.native_file_path(path)
    }

    fn runtime(&self) -> Option<Arc<RuntimePaths>> {
        self.inner.runtime()
    }

    async fn read_text_file(&self, path: &str) -> Result<String, FileError> {
        self.inner.read_text_file(&self.absolute(path)).await
    }

    async fn read_text_file_bounded(
        &self,
        path: &str,
        max_bytes: usize,
    ) -> Result<String, FileError> {
        self.inner
            .read_text_file_bounded(&self.absolute(path), max_bytes)
            .await
    }

    async fn read_text_lines(&self, path: &str) -> Result<Vec<String>, FileError> {
        self.inner.read_text_lines(&self.absolute(path)).await
    }

    async fn read_binary_file(&self, path: &str) -> Result<Vec<u8>, FileError> {
        self.inner.read_binary_file(&self.absolute(path)).await
    }

    async fn write_file(&self, path: &str, content: &[u8]) -> Result<(), FileError> {
        let absolute = self.absolute(path);
        self.inner.write_file(&absolute, content).await
    }

    async fn write_new_file(&self, path: &str, content: &[u8]) -> Result<(), FileError> {
        let absolute = self.absolute(path);
        self.inner.write_new_file(&absolute, content).await
    }

    async fn append_file(&self, path: &str, content: &[u8]) -> Result<(), FileError> {
        let absolute = self.absolute(path);
        self.inner.append_file(&absolute, content).await
    }

    fn open_append_file(&self, path: &str) -> Result<Box<dyn AppendFile>, FileError> {
        let absolute = self.absolute(path);
        self.inner.open_append_file(&absolute)
    }

    async fn truncate_file(&self, path: &str) -> Result<(), FileError> {
        let absolute = self.absolute(path);
        self.inner.truncate_file(&absolute).await
    }

    async fn rename_file(&self, from: &str, to: &str) -> Result<(), FileError> {
        let from = self.absolute(from);
        let to = self.absolute(to);
        self.inner.rename_file(&from, &to).await
    }

    async fn file_info(&self, path: &str) -> Result<FileInfo, FileError> {
        self.inner.file_info(&self.absolute(path)).await
    }

    async fn list_dir(&self, path: &str) -> Result<Vec<String>, FileError> {
        self.inner.list_dir(&self.absolute(path)).await
    }

    async fn has_file_with_suffix(&self, dir: &str, suffix: &str) -> Result<bool, FileError> {
        self.inner
            .has_file_with_suffix(&self.absolute(dir), suffix)
            .await
    }

    async fn canonical_path(&self, path: &str) -> Result<PathBuf, FileError> {
        self.inner.canonical_path(&self.absolute(path)).await
    }

    async fn exists(&self, path: &str) -> bool {
        self.inner.exists(&self.absolute(path)).await
    }

    async fn create_dir(&self, path: &str) -> Result<(), FileError> {
        let absolute = self.absolute(path);
        self.inner.create_dir(&absolute).await
    }

    async fn remove(&self, path: &str) -> Result<(), FileError> {
        let absolute = self.absolute(path);
        self.inner.remove(&absolute).await
    }

    async fn create_temp_dir(&self) -> Result<PathBuf, FileError> {
        self.inner.create_temp_dir().await
    }

    async fn create_temp_file(&self) -> Result<PathBuf, FileError> {
        self.inner.create_temp_file().await
    }

    async fn cleanup(&self) {
        // The shared env owns the harness temp; a per-task view must not
        // delete it while other agents still use the same sandbox.
    }
}

#[async_trait]
impl HostShell for CwdScopedHost {
    async fn exec(
        &self,
        command: &str,
        options: ShellExecOptions,
    ) -> Result<ShellOutput, ExecutionError> {
        let mut options = options;
        options.cwd = Some(match options.cwd {
            Some(cwd) if cwd.is_absolute() => cwd,
            Some(cwd) => self.cwd.join(cwd),
            None => self.cwd.clone(),
        });
        self.inner.exec(command, options).await
    }

    async fn cleanup(&self) {
        // Shared shell resources stay with the inner env.
    }
}

#[async_trait]
impl HostFs for SandboxedEnv {
    fn cwd(&self) -> &Path {
        &self.cwd
    }

    fn native_file_path(&self, path: &str) -> PathBuf {
        let path = path.trim().strip_prefix("file://").unwrap_or(path.trim());
        // A POSIX-looking `/c:/dir` path originated on Windows.
        #[cfg(windows)]
        if let Some(rest) = path.strip_prefix('/') {
            let bytes = rest.as_bytes();
            if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
                return PathBuf::from(rest);
            }
        }
        PathBuf::from(path)
    }

    fn runtime(&self) -> Option<Arc<RuntimePaths>> {
        self.runtime.clone()
    }

    async fn read_text_file(&self, path: &str) -> Result<String, FileError> {
        let path = self.absolute_path(path);
        self.mobile_check(&path)?;
        std::fs::read_to_string(&path).map_err(|error| FileError::io(error, path))
    }

    async fn read_text_file_bounded(
        &self,
        path: &str,
        max_bytes: usize,
    ) -> Result<String, FileError> {
        let path = self.absolute_path(path);
        self.mobile_check(&path)?;
        let bytes = std::fs::read(&path).map_err(|error| FileError::io(error, path))?;
        let slice = if bytes.len() > max_bytes {
            &bytes[..max_bytes]
        } else {
            &bytes[..]
        };
        Ok(String::from_utf8_lossy(slice).into_owned())
    }

    async fn read_text_lines(&self, path: &str) -> Result<Vec<String>, FileError> {
        Ok(self
            .read_text_file(path)
            .await?
            .lines()
            .map(str::to_owned)
            .collect())
    }

    async fn read_binary_file(&self, path: &str) -> Result<Vec<u8>, FileError> {
        let path = self.absolute_path(path);
        self.mobile_check(&path)?;
        std::fs::read(&path).map_err(|error| FileError::io(error, path))
    }

    async fn write_file(&self, path: &str, content: &[u8]) -> Result<(), FileError> {
        let path = self.absolute_path(path);
        self.fence(&path)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| FileError::io(error, parent))?;
        }
        std::fs::write(&path, content).map_err(|error| FileError::io(error, path))
    }

    async fn write_new_file(&self, path: &str, content: &[u8]) -> Result<(), FileError> {
        let path = self.absolute_path(path);
        self.fence(&path)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| FileError::io(error, parent))?;
        }
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
            .map_err(|error| FileError::io(error, &path))?;
        std::io::Write::write_all(&mut file, content).map_err(|error| FileError::io(error, path))
    }

    async fn append_file(&self, path: &str, content: &[u8]) -> Result<(), FileError> {
        let path = self.absolute_path(path);
        self.fence(&path)?;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|error| FileError::io(error, &path))?;
        std::io::Write::write_all(&mut file, content).map_err(|error| FileError::io(error, path))
    }

    fn open_append_file(&self, path: &str) -> Result<Box<dyn AppendFile>, FileError> {
        let path = self.absolute_path(path);
        self.fence(&path)?;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|error| FileError::io(error, path))?;
        Ok(Box::new(file))
    }

    async fn truncate_file(&self, path: &str) -> Result<(), FileError> {
        let path = self.absolute_path(path);
        self.fence(&path)?;
        std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&path)
            .map(|_| ())
            .map_err(|error| FileError::io(error, path))
    }

    async fn rename_file(&self, from: &str, to: &str) -> Result<(), FileError> {
        let from = self.absolute_path(from);
        let to = self.absolute_path(to);
        self.fence(&from)?;
        self.fence(&to)?;
        std::fs::rename(&from, &to).map_err(|error| FileError::io(error, from))
    }

    async fn file_info(&self, path: &str) -> Result<FileInfo, FileError> {
        let path = self.absolute_path(path);
        self.mobile_check(&path)?;
        let metadata = std::fs::metadata(&path).map_err(|error| FileError::io(error, &path))?;
        Ok(FileInfo {
            path: path.clone(),
            is_file: metadata.is_file(),
            is_dir: metadata.is_dir(),
            len: metadata.len(),
            modified_ms: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|duration| duration.as_millis() as i64),
        })
    }

    async fn list_dir(&self, path: &str) -> Result<Vec<String>, FileError> {
        let path = self.absolute_path(path);
        self.mobile_check(&path)?;
        let mut names = Vec::new();
        for entry in std::fs::read_dir(&path).map_err(|error| FileError::io(error, &path))? {
            let entry = entry.map_err(|error| FileError::io(error, &path))?;
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
        names.sort();
        Ok(names)
    }

    async fn has_file_with_suffix(&self, dir: &str, suffix: &str) -> Result<bool, FileError> {
        let dir = self.absolute_path(dir);
        self.mobile_check(&dir)?;
        let entries = std::fs::read_dir(&dir).map_err(|error| FileError::io(error, &dir))?;
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().ends_with(suffix) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn canonical_path(&self, path: &str) -> Result<PathBuf, FileError> {
        let path = self.absolute_path(path);
        self.mobile_check(&path)?;
        match std::fs::canonicalize(&path) {
            Ok(path) => Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
                    let parent = std::fs::canonicalize(parent)
                        .map_err(|error| FileError::io(error, parent))?;
                    Ok(parent.join(name))
                } else {
                    Err(FileError::io(error, path))
                }
            }
            Err(error) => Err(FileError::io(error, path)),
        }
    }

    async fn exists(&self, path: &str) -> bool {
        let path = self.absolute_path(path);
        self.mobile_check(&path).is_ok() && path.exists()
    }

    async fn create_dir(&self, path: &str) -> Result<(), FileError> {
        let path = self.absolute_path(path);
        self.fence(&path)?;
        std::fs::create_dir_all(&path).map_err(|error| FileError::io(error, path))
    }

    async fn remove(&self, path: &str) -> Result<(), FileError> {
        let path = self.absolute_path(path);
        self.fence(&path)?;
        let metadata = match std::fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(FileError::io(error, &path)),
        };
        if metadata.is_dir() {
            std::fs::remove_dir_all(&path).map_err(|error| FileError::io(error, path))
        } else {
            std::fs::remove_file(&path).map_err(|error| FileError::io(error, path))
        }
    }

    async fn create_temp_dir(&self) -> Result<PathBuf, FileError> {
        std::fs::create_dir_all(&self.temp_root)
            .map_err(|error| FileError::io(error, &self.temp_root))?;
        let path = self.temp_root.join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&path).map_err(|error| FileError::io(error, path.clone()))?;
        self.register_harness_temp(&path);
        Ok(path)
    }

    async fn create_temp_file(&self) -> Result<PathBuf, FileError> {
        std::fs::create_dir_all(&self.temp_root)
            .map_err(|error| FileError::io(error, &self.temp_root))?;
        let path = self.temp_root.join(format!("{}.tmp", uuid::Uuid::new_v4()));
        std::fs::File::create(&path).map_err(|error| FileError::io(error, path.clone()))?;
        self.register_harness_temp(&path);
        Ok(path)
    }

    async fn cleanup(&self) {
        let _ = std::fs::remove_dir_all(&self.temp_root);
        self.shell.cleanup().await;
    }
}

#[async_trait]
impl HostShell for SandboxedEnv {
    async fn exec(
        &self,
        command: &str,
        options: ShellExecOptions,
    ) -> Result<ShellOutput, ExecutionError> {
        if self.mobile_active() {
            return Err(ExecutionError::new(
                ExecutionErrorCode::ShellUnavailable,
                "shell and background processes are disabled on the Android phone node",
            ));
        }
        if !self.sandbox.is_confined() || self.is_escalated() {
            return self.shell.exec(command, options).await;
        }

        let ShellExecOptions {
            shell,
            cwd,
            env,
            inherit_env,
            timeout,
            cancel,
            on_stdout,
            on_stderr,
        } = options;

        let (program, args) = match shell {
            Some(ShellOverride { mut args, program }) => {
                args.push(command.to_string());
                (PathBuf::from(program), args)
            }
            None => match resolve_bash() {
                Some(program) => (program, vec!["-c".to_string(), command.to_string()]),
                None => {
                    return Err(ExecutionError::new(
                        ExecutionErrorCode::ShellUnavailable,
                        "bash was not found on this host",
                    ))
                }
            },
        };
        let msys = looks_like_msys(&program);

        let mut child_env: HashMap<String, String> = HashMap::new();
        if inherit_env {
            for (name, value) in std::env::vars_os() {
                let name = name.to_string_lossy().into_owned();
                if HOST_PRIVATE_ENV.contains(&name.as_str()) {
                    continue;
                }
                child_env.insert(name, value.to_string_lossy().into_owned());
            }
        }
        for (name, value) in env {
            if HOST_PRIVATE_ENV.contains(&name.as_str()) {
                continue;
            }
            child_env.insert(name, value);
        }
        if let Some(runtime) = &self.runtime {
            runtime.apply(&mut child_env);
        }

        let spec = CommandSpec {
            program,
            args,
            cwd: cwd.unwrap_or_else(|| self.cwd.clone()),
            env: child_env,
            // The host environment was already copied with private entries removed.
            inherit_env: false,
            msys,
        };
        let timeout = timeout.filter(|duration| !duration.is_zero());

        let mut stdout_cb = |text: &str| {
            if let Some(callback) = on_stdout.as_ref() {
                callback(text);
            }
        };
        let mut stderr_cb = |text: &str| {
            if let Some(callback) = on_stderr.as_ref() {
                callback(text);
            }
        };

        let output = self
            .sandbox
            .exec(
                spec,
                timeout,
                cancel.as_ref(),
                &mut stdout_cb,
                &mut stderr_cb,
            )
            .await
            .map_err(Self::map_exec_error)?;

        Ok(ShellOutput {
            stdout: output.stdout,
            stderr: output.stderr,
            exit_code: output.exit_code,
        })
    }

    async fn cleanup(&self) {
        self.shell.cleanup().await;
    }
}

/// Locate bash: `XGRASS_BASH_PATH`, then the usual Git-for-Windows locations or
/// `bash` on PATH.
pub fn resolve_bash() -> Option<PathBuf> {
    if let Some(configured) = std::env::var_os("XGRASS_BASH_PATH") {
        let path = PathBuf::from(configured);
        if path.is_file() {
            return Some(path);
        }
    }
    if cfg!(windows) {
        let mut candidates: Vec<PathBuf> = Vec::new();
        for variable in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(root) = std::env::var_os(variable) {
                candidates.push(PathBuf::from(root).join("Git/bin/bash.exe"));
            }
        }
        if let Some(path) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path) {
                let git = dir.join("git.exe");
                if git.is_file() {
                    if let Some(root) = dir.parent() {
                        candidates.push(root.join("bin/bash.exe"));
                    }
                }
            }
        }
        for candidate in candidates {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let names = if cfg!(windows) {
        vec!["bash.exe", "bash"]
    } else {
        vec!["bash", "sh"]
    };
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for name in &names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                let lowered = candidate.to_string_lossy().to_ascii_lowercase();
                if lowered.contains("system32\\bash") || lowered.contains("sysnative\\bash") {
                    continue;
                }
                return Some(candidate);
            }
        }
    }
    for candidate in ["/bin/bash", "/bin/sh"] {
        let path = PathBuf::from(candidate);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

/// MSYS2/Cygwin binaries need the sandbox's compatibility token.
fn looks_like_msys(program: &Path) -> bool {
    let lowered = program.to_string_lossy().to_ascii_lowercase();
    let name = program
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        name.as_str(),
        "bash.exe" | "sh.exe" | "dash.exe" | "uname.exe" | "grep.exe" | "sed.exe" | "awk.exe"
    ) || lowered.contains("\\usr\\bin\\")
        || lowered.contains("\\msys")
        || lowered.contains("\\cygwin")
        || lowered.contains("/usr/bin/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use xgrass_sandbox::SandboxMode;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xgrass-host-env-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn env_for(dir: &Path, mode: SandboxMode) -> SandboxedEnv {
        let sandbox = Sandbox::new(mode, dir).unwrap();
        SandboxedEnv::new(dir, sandbox)
    }

    #[tokio::test]
    async fn file_fence_allows_the_workspace_and_denies_the_sibling() {
        let dir = temp_dir();
        let workspace = dir.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let env = env_for(&workspace, SandboxMode::WorkspaceWrite);

        env.write_file("inside.txt", b"ok").await.unwrap();
        assert_eq!(
            std::fs::read_to_string(workspace.join("inside.txt")).unwrap(),
            "ok"
        );

        let outside = std::env::temp_dir()
            .parent()
            .unwrap_or_else(|| Path::new("/"))
            .join(format!("xgrass-outside-{}.txt", uuid::Uuid::new_v4()));
        let error = env
            .write_file(&outside.to_string_lossy(), b"no")
            .await
            .unwrap_err();
        assert_eq!(error.code, FileErrorCode::PermissionDenied);
        assert!(error
            .message
            .contains("[sandbox: file access denied under workspace-write mode]"));
        assert!(!outside.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn task_scoped_host_resolves_relative_paths_in_the_task_dir_and_shares_the_workspace() {
        let dir = temp_dir();
        let workspace = dir.join("workspace");
        let task = workspace.join("tasks").join("12");
        std::fs::create_dir_all(&task).unwrap();
        let sandbox = Sandbox::new(SandboxMode::WorkspaceWrite, &workspace).unwrap();
        let env = Arc::new(SandboxedEnv::new(&workspace, sandbox));
        let scoped = CwdScopedHost::new(&task, env);

        assert_eq!(scoped.cwd(), task);
        scoped.write_file("note.txt", b"ok").await.unwrap();
        assert_eq!(
            std::fs::read_to_string(task.join("note.txt")).unwrap(),
            "ok"
        );

        // Every task's output is shared: a sibling task's file and the parent
        // directory are readable and writable in place.
        let sibling = workspace.join("tasks").join("sibling.txt");
        std::fs::write(&sibling, b"from-other-task").unwrap();
        assert_eq!(
            scoped
                .read_text_file(&sibling.to_string_lossy())
                .await
                .unwrap(),
            "from-other-task"
        );
        scoped
            .write_file("../sibling.txt", b"shared")
            .await
            .unwrap();
        assert_eq!(std::fs::read_to_string(&sibling).unwrap(), "shared");

        let other_task = workspace.join("tasks").join("13").join("out.txt");
        std::fs::create_dir_all(other_task.parent().unwrap()).unwrap();
        std::fs::write(&other_task, b"before").unwrap();
        scoped
            .write_file(&other_task.to_string_lossy(), b"after")
            .await
            .unwrap();
        assert_eq!(std::fs::read_to_string(&other_task).unwrap(), "after");

        let shared = workspace.join("uploads").join("file.txt");
        std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
        std::fs::write(&shared, b"upload").unwrap();
        scoped
            .write_file(&shared.to_string_lossy(), b"overwrite")
            .await
            .unwrap();
        assert_eq!(std::fs::read_to_string(&shared).unwrap(), "overwrite");

        // Outside the sandbox root is still denied.
        let outside = std::env::temp_dir()
            .parent()
            .unwrap_or_else(|| Path::new("/"))
            .join(format!("xgrass-outside-{}.txt", uuid::Uuid::new_v4()));
        let error = scoped
            .write_file(&outside.to_string_lossy(), b"no")
            .await
            .unwrap_err();
        assert_eq!(error.code, FileErrorCode::PermissionDenied);
        assert!(!outside.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn task_scoped_shell_defaults_to_the_task_dir_and_stays_in_the_workspace() {
        let dir = temp_dir();
        let workspace = dir.join("workspace");
        let task = workspace.join("tasks").join("12");
        std::fs::create_dir_all(&task).unwrap();
        let sandbox = Sandbox::new(SandboxMode::WorkspaceWrite, &workspace).unwrap();
        let env = Arc::new(SandboxedEnv::new(&workspace, sandbox));
        let scoped = CwdScopedHost::new(&task, env);
        let shell = ShellOverride {
            program: "/bin/sh".into(),
            args: vec!["-c".into()],
        };

        let output = scoped
            .exec(
                "echo inside > inside.txt; pwd",
                ShellExecOptions {
                    shell: Some(shell.clone()),
                    inherit_env: false,
                    ..Default::default()
                },
            )
            .await;
        let output = match output {
            Ok(output) => output,
            // Platforms without a confinement runner fail closed; the point
            // here is the cwd and fence, not runner availability.
            Err(error) if error.code == ExecutionErrorCode::ShellUnavailable => return,
            Err(error) => panic!("shell failed: {error:?}"),
        };
        assert!(
            task.join("inside.txt").is_file(),
            "stdout={:?} stderr={:?}",
            output.stdout,
            output.stderr
        );
        let expected = std::fs::canonicalize(&task).unwrap();
        assert_eq!(
            output.stdout.trim(),
            expected.to_string_lossy(),
            "shell did not default to the task dir"
        );

        let outside = std::env::temp_dir()
            .parent()
            .unwrap_or_else(|| Path::new("/"))
            .join(format!("xgrass-outside-{}.txt", uuid::Uuid::new_v4()));
        let denied = scoped
            .exec(
                &format!("echo no > '{}'", outside.display()),
                ShellExecOptions {
                    shell: Some(shell),
                    inherit_env: false,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_ne!(denied.exit_code, 0, "stderr={:?}", denied.stderr);
        assert!(!outside.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn read_only_denies_the_write_tool_even_inside_the_workspace() {
        let dir = temp_dir();
        let env = env_for(&dir, SandboxMode::ReadOnly);
        let error = env.write_file("blocked.txt", b"no").await.unwrap_err();
        assert_eq!(error.code, FileErrorCode::PermissionDenied);
        assert!(error
            .message
            .contains("[sandbox: file access denied under read-only mode]"));
        assert!(!dir.join("blocked.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_active_escalation_bypasses_the_fence_until_its_call_ends() {
        let dir = temp_dir();
        let env = env_for(&dir, SandboxMode::ReadOnly);
        env.begin_escalation("call-1");
        env.write_file("approved.txt", b"ok").await.unwrap();
        env.end_escalation("call-1");
        let error = env.write_file("denied.txt", b"no").await.unwrap_err();
        assert_eq!(error.code, FileErrorCode::PermissionDenied);
        assert!(!dir.join("denied.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn full_access_does_not_fence() {
        let dir = temp_dir();
        let env = env_for(&dir, SandboxMode::DangerFullAccess);
        env.write_file("allowed.txt", b"ok").await.unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("allowed.txt")).unwrap(),
            "ok"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn confined_shell_filters_host_private_environment() {
        let dir = temp_dir();
        let env = env_for(&dir, SandboxMode::WorkspaceWrite);
        std::env::set_var("XGRASS_SESSION_ID", "hidden");
        let shell = if cfg!(windows) {
            ShellOverride {
                program: std::env::var_os("ComSpec")
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "cmd.exe".into()),
                args: vec!["/d".into(), "/c".into()],
            }
        } else {
            ShellOverride {
                program: "/bin/sh".into(),
                args: vec!["-c".into()],
            }
        };
        let output = env
            .exec(
                if cfg!(windows) {
                    "echo %XGRASS_SESSION_ID%"
                } else {
                    "echo $XGRASS_SESSION_ID"
                },
                ShellExecOptions {
                    shell: Some(shell),
                    cwd: Some(dir.clone()),
                    inherit_env: true,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        std::env::remove_var("XGRASS_SESSION_ID");
        assert!(
            !output.stdout.contains("hidden"),
            "stdout={:?}",
            output.stdout
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn mobile_root_fences_reads_writes_traversal_and_shell() {
        let root = temp_dir();
        let workspace = root.join("workspace");
        let data = root.join("data");
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("xgrass.db"), b"secret").unwrap();
        std::fs::write(workspace.join("ok.txt"), b"ok").unwrap();
        let sandbox = Sandbox::new(SandboxMode::WorkspaceWrite, &workspace).unwrap();
        let env = SandboxedEnv::new(&workspace, sandbox).with_mobile_root(root.clone());

        assert_eq!(env.read_text_file("ok.txt").await.unwrap(), "ok");
        let secret = data.join("xgrass.db").to_string_lossy().into_owned();
        let denied = env.read_text_file(&secret).await.unwrap_err();
        assert_eq!(denied.code, FileErrorCode::PermissionDenied);
        let traversal = env.read_text_file("../data/xgrass.db").await.unwrap_err();
        assert_eq!(traversal.code, FileErrorCode::PermissionDenied);
        let write_outside = env.write_file(&secret, b"x").await.unwrap_err();
        assert_eq!(write_outside.code, FileErrorCode::PermissionDenied);
        assert!(!env.exists(&secret).await);
        assert!(env
            .mobile_check(&root.join("local-tls").join("key.pem"))
            .is_err());
        // Escalation never unlocks the mobile workspace boundary.
        env.begin_escalation("call");
        assert!(env.write_file(&secret, b"x").await.is_err());
        env.end_escalation("call");
        // Shell/PTY execution is disabled on embedded mobile nodes.
        let shell = env
            .exec("echo hi", ShellExecOptions::default())
            .await
            .unwrap_err();
        assert_eq!(shell.code, ExecutionErrorCode::ShellUnavailable);
        // Registered harness temp files remain usable.
        let temp = env.create_temp_file().await.unwrap();
        env.write_file(&temp.to_string_lossy(), b"temp")
            .await
            .unwrap();
        assert_eq!(
            env.read_text_file(&temp.to_string_lossy()).await.unwrap(),
            "temp"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
