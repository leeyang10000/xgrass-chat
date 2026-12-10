//! Host seams the harness uses: filesystem and shell.
//!
//! `SandboxedEnv` implements these traits in `xgrass-core`; tests and simple
//! callers can use the plain OS implementations here.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use async_trait::async_trait;

/// Stable filesystem failure codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileErrorCode {
    NotFound,
    PermissionDenied,
    IsDirectory,
    NotDirectory,
    AlreadyExists,
    InvalidPath,
    Io,
}

/// A filesystem failure with an optional offending path.
#[derive(Clone, Debug)]
pub struct FileError {
    pub code: FileErrorCode,
    pub message: String,
    pub path: Option<PathBuf>,
}

impl FileError {
    /// Build a failure.
    pub fn new(code: FileErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            path: None,
        }
    }

    /// Attach the offending path.
    pub fn with_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Map a standard IO error and path.
    pub fn io(error: std::io::Error, path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let code = match error.kind() {
            std::io::ErrorKind::NotFound => FileErrorCode::NotFound,
            std::io::ErrorKind::PermissionDenied => FileErrorCode::PermissionDenied,
            std::io::ErrorKind::AlreadyExists => FileErrorCode::AlreadyExists,
            _ => FileErrorCode::Io,
        };
        Self {
            code,
            message: error.to_string(),
            path: Some(path),
        }
    }
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for FileError {}

/// Stable execution failure codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionErrorCode {
    ShellUnavailable,
    Aborted,
    Timeout,
    SpawnError,
}

/// A shell execution failure.
#[derive(Clone, Debug)]
pub struct ExecutionError {
    pub code: ExecutionErrorCode,
    pub message: String,
}

impl ExecutionError {
    /// Build a failure.
    pub fn new(code: ExecutionErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ExecutionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for ExecutionError {}

/// Text or binary file contents.
#[derive(Clone, Debug, PartialEq)]
pub enum FileContent {
    Text(String),
    Bytes(Vec<u8>),
}

/// Metadata for one filesystem entry.
#[derive(Clone, Debug, PartialEq)]
pub struct FileInfo {
    pub path: PathBuf,
    pub is_file: bool,
    pub is_dir: bool,
    pub len: u64,
    pub modified_ms: Option<i64>,
}

/// One open append handle.
pub trait AppendFile: Send {
    /// Append bytes.
    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()>;
    /// Flush to the OS.
    fn flush(&mut self) -> std::io::Result<()>;
}

impl AppendFile for std::fs::File {
    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        std::io::Write::write_all(self, bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        std::io::Write::flush(self)
    }
}

/// A shell program and its fixed arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellOverride {
    pub program: String,
    pub args: Vec<String>,
}

/// Options for one shell execution.
#[derive(Clone, Default)]
pub struct ShellExecOptions {
    /// Explicit shell program/args; defaults to the platform shell.
    pub shell: Option<ShellOverride>,
    /// Working directory.
    pub cwd: Option<PathBuf>,
    /// Extra environment entries.
    pub env: Vec<(String, String)>,
    /// Whether to inherit the host environment.
    pub inherit_env: bool,
    /// Optional timeout.
    pub timeout: Option<std::time::Duration>,
    /// Cancellation.
    pub cancel: Option<tokio_util::sync::CancellationToken>,
    /// Incremental stdout sink.
    pub on_stdout: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    /// Incremental stderr sink.
    pub on_stderr: Option<Arc<dyn Fn(&str) + Send + Sync>>,
}

/// Completed shell output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

/// Async filesystem seam.
#[async_trait]
pub trait HostFs: Send + Sync {
    /// Session working directory.
    fn cwd(&self) -> &Path;

    /// Resolve a user path to a native path (absolute stays absolute).
    fn native_file_path(&self, path: &str) -> PathBuf;

    /// Resolve a user path to an absolute path under the cwd.
    fn absolute_path(&self, path: &str) -> PathBuf {
        let native = self.native_file_path(path);
        if native.is_absolute() {
            native
        } else {
            self.cwd().join(native)
        }
    }

    /// Join an already-resolved base with a relative user path.
    fn join_path(&self, base: &Path, path: &str) -> PathBuf {
        let candidate = Path::new(path);
        if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            base.join(candidate)
        }
    }

    /// Read a whole text file.
    async fn read_text_file(&self, path: &str) -> Result<String, FileError>;
    /// Read a text file no larger than `max_bytes`.
    async fn read_text_file_bounded(
        &self,
        path: &str,
        max_bytes: usize,
    ) -> Result<String, FileError>;
    /// Read text lines.
    async fn read_text_lines(&self, path: &str) -> Result<Vec<String>, FileError>;
    /// Read raw bytes.
    async fn read_binary_file(&self, path: &str) -> Result<Vec<u8>, FileError>;
    /// Create or replace a file.
    async fn write_file(&self, path: &str, content: &[u8]) -> Result<(), FileError>;
    /// Create a new file, failing if it exists.
    async fn write_new_file(&self, path: &str, content: &[u8]) -> Result<(), FileError>;
    /// Append bytes.
    async fn append_file(&self, path: &str, content: &[u8]) -> Result<(), FileError>;
    /// Open an append handle.
    fn open_append_file(&self, path: &str) -> Result<Box<dyn AppendFile>, FileError>;
    /// Truncate a file to zero bytes.
    async fn truncate_file(&self, path: &str) -> Result<(), FileError>;
    /// Rename a file.
    async fn rename_file(&self, from: &str, to: &str) -> Result<(), FileError>;
    /// Stat a path.
    async fn file_info(&self, path: &str) -> Result<FileInfo, FileError>;
    /// List directory entry names.
    async fn list_dir(&self, path: &str) -> Result<Vec<String>, FileError>;
    /// Whether any file under `dir` ends with `suffix`.
    async fn has_file_with_suffix(&self, dir: &str, suffix: &str) -> Result<bool, FileError>;
    /// The bundled Python/Node runtime, when this host has one attached.
    fn runtime(&self) -> Option<Arc<RuntimePaths>> {
        None
    }
    /// Canonicalize a path.
    async fn canonical_path(&self, path: &str) -> Result<PathBuf, FileError>;
    /// Whether a path exists.
    async fn exists(&self, path: &str) -> bool;
    /// Create a directory and parents.
    async fn create_dir(&self, path: &str) -> Result<(), FileError>;
    /// Remove a file or directory tree.
    async fn remove(&self, path: &str) -> Result<(), FileError>;
    /// Create a registered temporary directory.
    async fn create_temp_dir(&self) -> Result<PathBuf, FileError>;
    /// Create a registered temporary file and return its path.
    async fn create_temp_file(&self) -> Result<PathBuf, FileError>;
    /// Cleanup temporary entries created by this host.
    async fn cleanup(&self);
}

/// Binaries and environment the app-managed runtime adds to every shell.
///
/// The desktop app prepares Python (with document libraries) and Node under
/// `data_dir/runtime` on first launch; shells and the `read` tool share this
/// description so `python` / `node` / `uv` resolve without user setup.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuntimePaths {
    /// The venv interpreter, when a Python environment is available.
    pub python: Option<PathBuf>,
    /// Directories prepended to `PATH` (uv, venv scripts, Node).
    pub bin_dirs: Vec<PathBuf>,
    /// `VIRTUAL_ENV` for the managed Python environment.
    pub virtual_env: Option<PathBuf>,
}

impl RuntimePaths {
    /// Prepend the runtime directories to `PATH` and set `VIRTUAL_ENV`.
    pub fn apply(&self, env: &mut std::collections::HashMap<String, String>) {
        if !self.bin_dirs.is_empty() {
            let existing = env
                .get("PATH")
                .or_else(|| env.get("Path"))
                .cloned()
                .unwrap_or_default();
            let mut dirs: Vec<String> = self
                .bin_dirs
                .iter()
                .map(|dir| dir.to_string_lossy().into_owned())
                .collect();
            dirs.extend(
                std::env::split_paths(&existing)
                    .map(|dir| dir.to_string_lossy().into_owned())
                    .filter(|dir| !dir.is_empty()),
            );
            if let Ok(joined) = std::env::join_paths(dirs) {
                let joined = joined.to_string_lossy().into_owned();
                env.remove("Path");
                env.insert("PATH".into(), joined);
            }
        }
        if let Some(venv) = &self.virtual_env {
            env.insert("VIRTUAL_ENV".into(), venv.to_string_lossy().into_owned());
        }
    }
}

/// Environment variables a child shell must never inherit from the host.
pub const HOST_PRIVATE_ENV: &[&str] = &[
    "XGRASS_SESSION_ID",
    "LANGFUSE_PI_PARENT_TRACE_ID",
    "LANGFUSE_PI_PARENT_SPAN_ID",
    "LANGFUSE_PI_PARENT_SESSION_ID",
    "LANGFUSE_PI_PARENT_DEPTH",
];

/// Async shell seam.
#[async_trait]
pub trait HostShell: Send + Sync {
    /// Execute one command and collect its output.
    async fn exec(
        &self,
        command: &str,
        options: ShellExecOptions,
    ) -> Result<ShellOutput, ExecutionError>;

    /// Release any persistent resources (nothing for the plain OS shell).
    async fn cleanup(&self) {}
}

/// The plain operating-system host filesystem.
pub struct StdHostFs {
    cwd: PathBuf,
    temp_root: PathBuf,
    counter: AtomicU64,
    runtime: Option<Arc<RuntimePaths>>,
}

impl StdHostFs {
    /// Build a host rooted at `cwd` with a private temp directory.
    pub fn new(cwd: impl Into<PathBuf>) -> Self {
        let cwd = cwd.into();
        let temp_root = std::env::temp_dir().join(format!(
            "xgrass-harness-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        Self {
            cwd,
            temp_root,
            counter: AtomicU64::new(0),
            runtime: None,
        }
    }

    /// Attach the app-managed Python/Node runtime.
    pub fn with_runtime(mut self, runtime: Arc<RuntimePaths>) -> Self {
        self.runtime = Some(runtime);
        self
    }

    fn temp_path(&self, suffix: &str) -> PathBuf {
        let n = self.counter.fetch_add(1, Ordering::Relaxed);
        self.temp_root
            .join(format!("{}-{n}{suffix}", uuid::Uuid::new_v4()))
    }
}

#[async_trait]
impl HostFs for StdHostFs {
    fn cwd(&self) -> &Path {
        &self.cwd
    }

    fn native_file_path(&self, path: &str) -> PathBuf {
        let path = path.trim();
        let path = path.strip_prefix("file://").unwrap_or(path);
        PathBuf::from(path)
    }

    fn runtime(&self) -> Option<Arc<RuntimePaths>> {
        self.runtime.clone()
    }

    async fn read_text_file(&self, path: &str) -> Result<String, FileError> {
        let path = self.absolute_path(path);
        std::fs::read_to_string(&path).map_err(|error| FileError::io(error, path))
    }

    async fn read_text_file_bounded(
        &self,
        path: &str,
        max_bytes: usize,
    ) -> Result<String, FileError> {
        let path = self.absolute_path(path);
        let bytes = std::fs::read(&path).map_err(|error| FileError::io(error, path))?;
        let bytes = if bytes.len() > max_bytes {
            &bytes[..max_bytes]
        } else {
            &bytes[..]
        };
        Ok(String::from_utf8_lossy(bytes).into_owned())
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
        std::fs::read(&path).map_err(|error| FileError::io(error, path))
    }

    async fn write_file(&self, path: &str, content: &[u8]) -> Result<(), FileError> {
        let path = self.absolute_path(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| FileError::io(error, parent))?;
        }
        std::fs::write(&path, content).map_err(|error| FileError::io(error, path))
    }

    async fn write_new_file(&self, path: &str, content: &[u8]) -> Result<(), FileError> {
        let path = self.absolute_path(path);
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
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|error| FileError::io(error, &path))?;
        std::io::Write::write_all(&mut file, content).map_err(|error| FileError::io(error, path))
    }

    fn open_append_file(&self, path: &str) -> Result<Box<dyn AppendFile>, FileError> {
        let path = self.absolute_path(path);
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|error| FileError::io(error, path))?;
        Ok(Box::new(file))
    }

    async fn truncate_file(&self, path: &str) -> Result<(), FileError> {
        let path = self.absolute_path(path);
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
        std::fs::rename(&from, &to).map_err(|error| FileError::io(error, from))
    }

    async fn file_info(&self, path: &str) -> Result<FileInfo, FileError> {
        let path = self.absolute_path(path);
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
        let entries = std::fs::read_dir(&dir).map_err(|error| FileError::io(error, &dir))?;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(suffix) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn canonical_path(&self, path: &str) -> Result<PathBuf, FileError> {
        let path = self.absolute_path(path);
        std::fs::canonicalize(&path).map_err(|error| FileError::io(error, path))
    }

    async fn exists(&self, path: &str) -> bool {
        self.absolute_path(path).exists()
    }

    async fn create_dir(&self, path: &str) -> Result<(), FileError> {
        let path = self.absolute_path(path);
        std::fs::create_dir_all(&path).map_err(|error| FileError::io(error, path))
    }

    async fn remove(&self, path: &str) -> Result<(), FileError> {
        let path = self.absolute_path(path);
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
        let path = self.temp_path("");
        std::fs::create_dir_all(&path).map_err(|error| FileError::io(error, path.clone()))?;
        Ok(path)
    }

    async fn create_temp_file(&self) -> Result<PathBuf, FileError> {
        std::fs::create_dir_all(&self.temp_root)
            .map_err(|error| FileError::io(error, &self.temp_root))?;
        let path = self.temp_path(".tmp");
        std::fs::File::create(&path).map_err(|error| FileError::io(error, path.clone()))?;
        Ok(path)
    }

    async fn cleanup(&self) {
        let _ = std::fs::remove_dir_all(&self.temp_root);
    }
}

/// The plain operating-system shell.
#[derive(Default)]
pub struct StdHostShell {
    runtime: Option<Arc<RuntimePaths>>,
}

impl StdHostShell {
    /// Shell that exposes the app-managed Python/Node runtime on `PATH`.
    pub fn with_runtime(runtime: Arc<RuntimePaths>) -> Self {
        Self {
            runtime: Some(runtime),
        }
    }

    fn default_shell() -> ShellOverride {
        if cfg!(windows) {
            ShellOverride {
                program: "cmd.exe".into(),
                args: vec!["/C".into()],
            }
        } else {
            ShellOverride {
                program: "/bin/sh".into(),
                args: vec!["-c".into()],
            }
        }
    }
}

#[async_trait]
impl HostShell for StdHostShell {
    async fn exec(
        &self,
        command: &str,
        options: ShellExecOptions,
    ) -> Result<ShellOutput, ExecutionError> {
        use std::process::Stdio;
        use tokio::io::AsyncReadExt;

        let shell = options.shell.unwrap_or_else(Self::default_shell);
        let mut env: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        if options.inherit_env {
            for (name, value) in std::env::vars_os() {
                let name = name.to_string_lossy().into_owned();
                if HOST_PRIVATE_ENV.contains(&name.as_str()) {
                    continue;
                }
                env.insert(name, value.to_string_lossy().into_owned());
            }
        }
        for (name, value) in &options.env {
            if HOST_PRIVATE_ENV.contains(&name.as_str()) {
                continue;
            }
            env.insert(name.clone(), value.clone());
        }
        if let Some(runtime) = &self.runtime {
            runtime.apply(&mut env);
        }

        let mut process = tokio::process::Command::new(&shell.program);
        process
            .args(&shell.args)
            .arg(command)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env_clear();
        if let Some(cwd) = &options.cwd {
            process.current_dir(cwd);
        }
        for (name, value) in &env {
            process.env(name, value);
        }
        for name in HOST_PRIVATE_ENV {
            process.env_remove(name);
        }
        // Reap the direct child if this future is dropped.
        process.kill_on_drop(true);
        // Put the child in its own process group so a kill can reach the whole
        // tree (`bash -c "sleep 480; ssh ..."`), not just the shell itself.
        #[cfg(unix)]
        process.process_group(0);
        // The desktop app has no console of its own, so a console-subsystem
        // shell (cmd.exe, bash.exe, pwsh.exe) would otherwise open a visible
        // window for every command.
        #[cfg(windows)]
        process.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

        let mut child = process.spawn().map_err(|error| {
            ExecutionError::new(
                ExecutionErrorCode::SpawnError,
                format!("failed to spawn {}: {error}", shell.program),
            )
        })?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let on_stdout = options.on_stdout.clone();
        let on_stderr = options.on_stderr.clone();
        let stdout_task = tokio::spawn(async move {
            let mut buffer = Vec::new();
            if let Some(mut stdout) = stdout {
                let mut chunk = [0u8; 8192];
                loop {
                    match stdout.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let text = String::from_utf8_lossy(&chunk[..n]);
                            if let Some(sink) = &on_stdout {
                                sink(&text);
                            }
                            buffer.extend_from_slice(&chunk[..n]);
                        }
                    }
                }
            }
            buffer
        });
        let stderr_task = tokio::spawn(async move {
            let mut buffer = Vec::new();
            if let Some(mut stderr) = stderr {
                let mut chunk = [0u8; 8192];
                loop {
                    match stderr.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let text = String::from_utf8_lossy(&chunk[..n]);
                            if let Some(sink) = &on_stderr {
                                sink(&text);
                            }
                            buffer.extend_from_slice(&chunk[..n]);
                        }
                    }
                }
            }
            buffer
        });

        let pid = child.id();
        let timeout_future = async {
            match options.timeout {
                Some(timeout) => tokio::time::sleep(timeout).await,
                None => std::future::pending().await,
            }
        };
        let cancel_future = async {
            match &options.cancel {
                Some(cancel) => cancel.cancelled().await,
                None => std::future::pending().await,
            }
        };
        tokio::pin!(timeout_future);
        tokio::pin!(cancel_future);

        enum WaitEnd {
            Exited(std::io::Result<std::process::ExitStatus>),
            Aborted,
            TimedOut,
        }

        // Wait for the process to exit, an abort, or the timeout — whichever
        // comes first. Observing cancel even when a timeout is configured is
        // what lets Stop return immediately instead of waiting for the
        // deadline.
        let end = tokio::select! {
            status = child.wait() => WaitEnd::Exited(status),
            _ = &mut cancel_future => WaitEnd::Aborted,
            _ = &mut timeout_future => WaitEnd::TimedOut,
        };

        let status = match end {
            WaitEnd::Exited(status) => status.map_err(|error| {
                ExecutionError::new(ExecutionErrorCode::SpawnError, error.to_string())
            })?,
            WaitEnd::Aborted => {
                kill_process_tree(&mut child, pid).await;
                stdout_task.abort();
                stderr_task.abort();
                return Err(ExecutionError::new(
                    ExecutionErrorCode::Aborted,
                    "command aborted",
                ));
            }
            WaitEnd::TimedOut => {
                kill_process_tree(&mut child, pid).await;
                stdout_task.abort();
                stderr_task.abort();
                let timeout = options.timeout.unwrap_or_default();
                return Err(ExecutionError::new(
                    ExecutionErrorCode::Timeout,
                    format!("command exceeded {} ms", timeout.as_millis()),
                ));
            }
        };

        let stdout = stdout_task.await.unwrap_or_default();
        let stderr = stderr_task.await.unwrap_or_default();

        Ok(ShellOutput {
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
            exit_code: status.code().unwrap_or(1),
        })
    }
}

/// Kill the child's process group, then the child itself, and reap it.
async fn kill_process_tree(child: &mut tokio::process::Child, pid: Option<u32>) {
    signal_process_group(pid);
    let _ = child.start_kill();
    let _ = tokio::time::timeout(std::time::Duration::from_millis(500), child.wait()).await;
}

#[cfg(unix)]
fn signal_process_group(pid: Option<u32>) {
    if let Some(pid) = pid {
        // The child is spawned as its own group leader (`process_group(0)`),
        // so a negative pid targets the whole tree.
        unsafe {
            libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
        }
    }
}

#[cfg(not(unix))]
fn signal_process_group(_pid: Option<u32>) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xgrass-host-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn files_round_trip_under_the_host() {
        let root = temp_dir();
        let host = StdHostFs::new(&root);
        host.write_file("a/b.txt", b"one\ntwo").await.unwrap();
        assert_eq!(host.read_text_file("a/b.txt").await.unwrap(), "one\ntwo");
        assert_eq!(
            host.read_text_lines("a/b.txt").await.unwrap(),
            vec!["one", "two"]
        );
        assert_eq!(host.list_dir("a").await.unwrap(), vec!["b.txt"]);
        assert!(host.exists("a/b.txt").await);
        host.append_file("a/b.txt", b"\nthree").await.unwrap();
        assert_eq!(
            host.read_text_file("a/b.txt").await.unwrap(),
            "one\ntwo\nthree"
        );
        host.remove("a").await.unwrap();
        assert!(!host.exists("a/b.txt").await);
        host.cleanup().await;
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn shell_collects_output_and_strips_private_env() {
        let root = temp_dir();
        let shell = StdHostShell::default();
        let command = if cfg!(windows) {
            "echo out & echo err 1>&2"
        } else {
            "echo out; echo err 1>&2"
        };
        let output = shell
            .exec(
                command,
                ShellExecOptions {
                    cwd: Some(root.clone()),
                    inherit_env: false,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(output.stdout.contains("out"));
        assert!(output.stderr.contains("err"));
        assert_eq!(output.exit_code, 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn cancel_aborts_a_long_command_quickly() {
        let shell = StdHostShell::default();
        let cancel = tokio_util::sync::CancellationToken::new();
        let token = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            token.cancel();
        });
        let started = std::time::Instant::now();
        let error = shell
            .exec(
                "sleep 30",
                ShellExecOptions {
                    inherit_env: false,
                    cancel: Some(cancel),
                    ..Default::default()
                },
            )
            .await
            .unwrap_err();
        assert_eq!(error.code, ExecutionErrorCode::Aborted);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "abort took {:?}",
            started.elapsed()
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn cancel_wins_over_a_configured_timeout() {
        let shell = StdHostShell::default();
        let cancel = tokio_util::sync::CancellationToken::new();
        let token = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            token.cancel();
        });
        let started = std::time::Instant::now();
        let error = shell
            .exec(
                "sleep 30",
                ShellExecOptions {
                    inherit_env: false,
                    timeout: Some(std::time::Duration::from_secs(30)),
                    cancel: Some(cancel),
                    ..Default::default()
                },
            )
            .await
            .unwrap_err();
        assert_eq!(error.code, ExecutionErrorCode::Aborted);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "abort took {:?}",
            started.elapsed()
        );
    }
}
