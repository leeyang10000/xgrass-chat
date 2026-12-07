//! The `ExecutionEnv` wrapper that enforces the DSH file policy on every
//! mutation and runs confined shells through `xgrass-sandbox`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use rpi_tools::env::{
    check_cancel_file, ExecutionEnv, FileContent, FileInfo, FileSystem, Shell, ShellExecOptions,
    ShellOutput,
};
use rpi_tools::error::{ExecutionError, ExecutionErrorCode, FileError, FileErrorCode};
use rpi_tools::file_mutation_queue::{MutatingEnv, MutationQueueRegistry};
use rpi_tools::OsExecutionEnv;
use tokio_util::sync::CancellationToken;
use xgrass_sandbox::{CommandSpec, ExecError, ExecErrorKind, Sandbox};

/// `OsExecutionEnv` plus the two DSH isolation layers.
pub struct SandboxedEnv {
    inner: Arc<OsExecutionEnv>,
    sandbox: Sandbox,
    registry: MutationQueueRegistry,
    /// Paths the harness itself created for staging (PowerShell scripts, temp
    /// dirs). They stay writable under `read-only` so a native shell can be
    /// staged; the model has no tool that registers paths here.
    harness_temp: Mutex<HashSet<PathBuf>>,
    /// Tool calls the user approved to run outside the confinement. The
    /// `before_tool_call` hook registers the id; `after_tool_call` clears it,
    /// so the bypass is scoped to one approved call. Entries also expire, so a
    /// cancelled call can never leave the fence open.
    escalations: Mutex<HashMap<String, Instant>>,
}

impl SandboxedEnv {
    pub fn new(inner: Arc<OsExecutionEnv>, sandbox: Sandbox) -> Self {
        Self {
            inner,
            sandbox,
            registry: MutationQueueRegistry::new(),
            harness_temp: Mutex::new(HashSet::new()),
            escalations: Mutex::new(HashMap::new()),
        }
    }

    /// Let one approved tool call bypass the sandbox until it finishes.
    pub fn begin_escalation(&self, tool_call_id: &str) {
        self.escalations
            .lock()
            .expect("escalation lock")
            .insert(tool_call_id.to_string(), Instant::now());
    }

    pub fn end_escalation(&self, tool_call_id: &str) {
        self.escalations
            .lock()
            .expect("escalation lock")
            .remove(tool_call_id);
    }

    fn is_escalated(&self) -> bool {
        let mut active = self.escalations.lock().expect("escalation lock");
        active.retain(|_, started| started.elapsed() < Duration::from_secs(60));
        !active.is_empty()
    }

    pub fn sandbox(&self) -> &Sandbox {
        &self.sandbox
    }

    fn fence(&self, path: &str) -> Result<(), FileError> {
        let path = Path::new(path);
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.inner.cwd().join(path)
        };
        self.fence_path(&absolute)
    }

    fn fence_path(&self, path: &Path) -> Result<(), FileError> {
        let key = xgrass_sandbox::canonical_key(path);
        if self.is_harness_temp(&key) || self.is_escalated() {
            return Ok(());
        }
        self.sandbox.check_write(path).map_err(|message| {
            FileError::new(FileErrorCode::PermissionDenied, message)
                .with_path(path.to_string_lossy().into_owned())
        })
    }

    fn register_harness_temp(&self, path: &Path) {
        let key = xgrass_sandbox::canonical_key(path);
        let mut registered = self.harness_temp.lock().expect("harness temp lock");
        if let Some(parent) = key.parent() {
            registered.insert(parent.to_path_buf());
        }
        registered.insert(key);
    }

    fn is_harness_temp(&self, key: &Path) -> bool {
        let registered = self.harness_temp.lock().expect("harness temp lock");
        registered
            .iter()
            .any(|root| xgrass_sandbox::is_path_under(key, root))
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

#[async_trait]
impl FileSystem for SandboxedEnv {
    fn cwd(&self) -> &Path {
        self.inner.cwd()
    }

    fn native_file_path(&self, path: &str) -> Option<PathBuf> {
        self.inner.native_file_path(path)
    }

    async fn absolute_path(
        &self,
        path: &str,
        cancel: Option<&CancellationToken>,
    ) -> Result<PathBuf, FileError> {
        self.inner.absolute_path(path, cancel).await
    }

    async fn join_path(
        &self,
        parts: &[&str],
        cancel: Option<&CancellationToken>,
    ) -> Result<PathBuf, FileError> {
        self.inner.join_path(parts, cancel).await
    }

    async fn read_text_file(
        &self,
        path: &str,
        cancel: Option<&CancellationToken>,
    ) -> Result<String, FileError> {
        self.inner.read_text_file(path, cancel).await
    }

    async fn read_text_file_bounded(
        &self,
        path: &str,
        max_bytes: usize,
        cancel: Option<&CancellationToken>,
    ) -> Result<Option<String>, FileError> {
        self.inner
            .read_text_file_bounded(path, max_bytes, cancel)
            .await
    }

    async fn read_text_lines(
        &self,
        path: &str,
        max_lines: Option<usize>,
        cancel: Option<&CancellationToken>,
    ) -> Result<Vec<String>, FileError> {
        self.inner.read_text_lines(path, max_lines, cancel).await
    }

    async fn read_binary_file(
        &self,
        path: &str,
        cancel: Option<&CancellationToken>,
    ) -> Result<Vec<u8>, FileError> {
        self.inner.read_binary_file(path, cancel).await
    }

    async fn write_file(
        &self,
        path: &str,
        content: FileContent,
        cancel: Option<&CancellationToken>,
    ) -> Result<(), FileError> {
        check_cancel_file(cancel, Some(path))?;
        self.fence(path)?;
        self.inner.write_file(path, content, cancel).await
    }

    async fn write_new_file(
        &self,
        path: &str,
        content: FileContent,
        cancel: Option<&CancellationToken>,
    ) -> Result<(), FileError> {
        check_cancel_file(cancel, Some(path))?;
        self.fence(path)?;
        self.inner.write_new_file(path, content, cancel).await
    }

    async fn append_file(
        &self,
        path: &str,
        content: FileContent,
        cancel: Option<&CancellationToken>,
    ) -> Result<(), FileError> {
        check_cancel_file(cancel, Some(path))?;
        self.fence(path)?;
        self.inner.append_file(path, content, cancel).await
    }

    async fn open_append_file(
        &self,
        path: &str,
    ) -> Result<Option<Box<dyn rpi_tools::env::AppendFile>>, FileError> {
        self.fence(path)?;
        self.inner.open_append_file(path).await
    }

    async fn truncate_file(
        &self,
        path: &str,
        len: u64,
        cancel: Option<&CancellationToken>,
    ) -> Result<(), FileError> {
        check_cancel_file(cancel, Some(path))?;
        self.fence(path)?;
        self.inner.truncate_file(path, len, cancel).await
    }

    async fn rename_file(
        &self,
        source: &str,
        dest: &str,
        cancel: Option<&CancellationToken>,
    ) -> Result<(), FileError> {
        check_cancel_file(cancel, Some(source))?;
        self.fence(source)?;
        self.fence(dest)?;
        self.inner.rename_file(source, dest, cancel).await
    }

    async fn file_info(
        &self,
        path: &str,
        cancel: Option<&CancellationToken>,
    ) -> Result<FileInfo, FileError> {
        self.inner.file_info(path, cancel).await
    }

    async fn list_dir(
        &self,
        path: &str,
        cancel: Option<&CancellationToken>,
    ) -> Result<Vec<FileInfo>, FileError> {
        self.inner.list_dir(path, cancel).await
    }

    async fn has_file_with_suffix(
        &self,
        path: &str,
        suffix: &str,
        cancel: Option<&CancellationToken>,
    ) -> Result<bool, FileError> {
        self.inner.has_file_with_suffix(path, suffix, cancel).await
    }

    async fn canonical_path(
        &self,
        path: &str,
        cancel: Option<&CancellationToken>,
    ) -> Result<PathBuf, FileError> {
        self.inner.canonical_path(path, cancel).await
    }

    async fn exists(
        &self,
        path: &str,
        cancel: Option<&CancellationToken>,
    ) -> Result<bool, FileError> {
        self.inner.exists(path, cancel).await
    }

    async fn create_dir(
        &self,
        path: &str,
        recursive: bool,
        cancel: Option<&CancellationToken>,
    ) -> Result<(), FileError> {
        check_cancel_file(cancel, Some(path))?;
        self.fence(path)?;
        self.inner.create_dir(path, recursive, cancel).await
    }

    async fn remove(
        &self,
        path: &str,
        recursive: bool,
        force: bool,
        cancel: Option<&CancellationToken>,
    ) -> Result<(), FileError> {
        check_cancel_file(cancel, Some(path))?;
        self.fence(path)?;
        self.inner.remove(path, recursive, force, cancel).await
    }

    async fn create_temp_dir(
        &self,
        prefix: Option<&str>,
        cancel: Option<&CancellationToken>,
    ) -> Result<PathBuf, FileError> {
        let path = self.inner.create_temp_dir(prefix, cancel).await?;
        self.register_harness_temp(&path);
        Ok(path)
    }

    async fn create_temp_file(
        &self,
        prefix: &str,
        suffix: &str,
        cancel: Option<&CancellationToken>,
    ) -> Result<PathBuf, FileError> {
        let path = self.inner.create_temp_file(prefix, suffix, cancel).await?;
        self.register_harness_temp(&path);
        Ok(path)
    }

    async fn cleanup(&self) {
        Shell::cleanup(self.inner.as_ref()).await;
    }
}

#[async_trait]
impl Shell for SandboxedEnv {
    async fn exec<'a>(
        &'a self,
        command: &str,
        options: ShellExecOptions<'a>,
    ) -> Result<ShellOutput, ExecutionError> {
        if !self.sandbox.is_confined() || self.is_escalated() {
            return self.inner.exec(command, options).await;
        }

        let ShellExecOptions {
            shell,
            cwd,
            env,
            inherit_env,
            timeout,
            cancel,
            mut on_stdout,
            mut on_stderr,
        } = options;

        let (program, args) = match shell {
            Some(override_shell) => {
                let mut args = override_shell.args;
                args.push(command.to_string());
                (override_shell.program, args)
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

        let spec = CommandSpec {
            program,
            args,
            cwd: cwd.unwrap_or_else(|| self.cwd().to_path_buf()),
            env: env.unwrap_or_default(),
            inherit_env,
            msys,
        };
        let timeout = timeout
            .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
            .map(Duration::from_secs_f64);

        let mut stdout_cb = |text: &str| {
            if let Some(callback) = on_stdout.as_mut() {
                callback(text);
            }
        };
        let mut stderr_cb = |text: &str| {
            if let Some(callback) = on_stderr.as_mut() {
                callback(text);
            }
        };

        let output = self
            .sandbox
            .exec(spec, timeout, cancel, &mut stdout_cb, &mut stderr_cb)
            .await
            .map_err(Self::map_exec_error)?;

        Ok(ShellOutput {
            stdout: output.stdout,
            stderr: output.stderr,
            exit_code: output.exit_code,
        })
    }

    async fn cleanup(&self) {
        Shell::cleanup(self.inner.as_ref()).await;
    }
}

#[async_trait]
impl MutatingEnv for SandboxedEnv {
    fn as_env(&self) -> &dyn ExecutionEnv {
        self
    }

    fn mutation_registry(&self) -> &MutationQueueRegistry {
        &self.registry
    }
}

impl ExecutionEnv for SandboxedEnv {}

/// The same precedence `OsExecutionEnv` uses: `RPI_BASH_PATH`, then the usual
/// Windows Git-for-Windows locations or `bash` on PATH.
fn resolve_bash() -> Option<PathBuf> {
    if let Some(configured) = std::env::var_os("RPI_BASH_PATH") {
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

/// MSYS2/Cygwin binaries cannot start under the write-restricted token: their
/// runtime builds the signal pipe with an SD naming the user SID and rewrites
/// the token default DACL. Windows gets a compatibility token for them that
/// still carries the Low integrity label and the capability-SID grants.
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

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xgrass-env-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn env_for(dir: &Path, mode: xgrass_sandbox::SandboxMode) -> SandboxedEnv {
        let sandbox = Sandbox::new(mode, dir).unwrap();
        SandboxedEnv::new(
            Arc::new(OsExecutionEnv::with_cwd(dir.to_path_buf())),
            sandbox,
        )
    }

    #[tokio::test]
    async fn file_fence_allows_the_workspace_and_denies_the_sibling() {
        let dir = temp_dir();
        let workspace = dir.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let env = env_for(&workspace, xgrass_sandbox::SandboxMode::WorkspaceWrite);

        env.write_file(
            &workspace.join("inside.txt").to_string_lossy(),
            FileContent::Text("ok".into()),
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(workspace.join("inside.txt")).unwrap(),
            "ok"
        );

        let outside = std::env::temp_dir()
            .parent()
            .unwrap_or_else(|| Path::new("/"))
            .join(format!("xgrass-outside-{}.txt", uuid::Uuid::new_v4()));
        let error = env
            .write_file(
                &outside.to_string_lossy(),
                FileContent::Text("no".into()),
                None,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code, FileErrorCode::PermissionDenied);
        assert!(error
            .message
            .contains("file access denied under workspace-write mode"));
        assert!(!outside.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn read_only_denies_the_write_tool_even_inside_the_workspace() {
        let dir = temp_dir();
        let env = env_for(&dir, xgrass_sandbox::SandboxMode::ReadOnly);
        let target = dir.join("blocked.txt");
        let error = env
            .write_file(
                &target.to_string_lossy(),
                FileContent::Text("no".into()),
                None,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code, FileErrorCode::PermissionDenied);
        assert!(error
            .message
            .contains("file access denied under read-only mode"));
        assert!(!target.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn full_access_does_not_fence() {
        let dir = temp_dir();
        let env = env_for(&dir, xgrass_sandbox::SandboxMode::DangerFullAccess);
        let target = dir.join("allowed.txt");
        env.write_file(
            &target.to_string_lossy(),
            FileContent::Text("ok".into()),
            None,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "ok");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn confined_bash_runs_when_available() {
        if resolve_bash().is_none() {
            return;
        }
        let dir = temp_dir();
        let env = env_for(&dir, xgrass_sandbox::SandboxMode::WorkspaceWrite);
        let output = env
            .exec("echo from-bash", ShellExecOptions::default())
            .await
            .unwrap();
        assert!(
            output.stdout.contains("from-bash"),
            "stdout={:?} stderr={:?} code={}",
            output.stdout,
            output.stderr,
            output.exit_code
        );

        // The compatibility token loses the write-restricted intersection but
        // keeps the Low label: a Medium object outside the grants stays denied.
        let outside = std::env::temp_dir()
            .parent()
            .unwrap_or_else(|| Path::new("/"))
            .join(format!("xgrass-bash-outside-{}.txt", uuid::Uuid::new_v4()));
        let escaped = outside.to_string_lossy().replace('\\', "/");
        let _ = env
            .exec(
                &format!("echo no > '{escaped}'"),
                ShellExecOptions::default(),
            )
            .await;
        assert!(!outside.exists(), "bash wrote outside the granted roots");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn strict_token_runs_native_powershell() {
        let program = std::env::var_os("SystemRoot")
            .map(|root| PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe"))
            .filter(|path| path.is_file())
            .or_else(|| {
                std::env::var_os("PATH").and_then(|path| {
                    std::env::split_paths(&path)
                        .map(|dir| dir.join("powershell.exe"))
                        .find(|path| path.is_file())
                })
            });
        let Some(program) = program else {
            return;
        };
        let dir = temp_dir();
        let env = env_for(&dir, xgrass_sandbox::SandboxMode::WorkspaceWrite);
        let output = env
            .exec(
                "Write-Output strict-ok",
                ShellExecOptions {
                    shell: Some(rpi_tools::env::ShellOverride {
                        program,
                        args: vec![
                            "-NoLogo".into(),
                            "-NoProfile".into(),
                            "-NonInteractive".into(),
                            "-Command".into(),
                        ],
                    }),
                    cwd: Some(dir.clone()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(
            output.stdout.contains("strict-ok"),
            "stdout={:?} stderr={:?} code={}",
            output.stdout,
            output.stderr,
            output.exit_code
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn read_only_stages_and_runs_native_powershell() {
        let program = std::env::var_os("SystemRoot")
            .map(|root| PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe"))
            .filter(|path| path.is_file());
        let Some(program) = program else {
            return;
        };
        let dir = temp_dir();
        let env = env_for(&dir, xgrass_sandbox::SandboxMode::ReadOnly);

        let staged = env
            .create_temp_file("xgrass-ps-", ".ps1", None)
            .await
            .unwrap();
        env.write_file(
            &staged.to_string_lossy(),
            FileContent::Text("Write-Output staged".into()),
            None,
        )
        .await
        .expect("harness staging is writable under read-only");
        let output = env
            .exec(
                "Write-Output read-only-ok",
                ShellExecOptions {
                    shell: Some(rpi_tools::env::ShellOverride {
                        program,
                        args: vec![
                            "-NoLogo".into(),
                            "-NoProfile".into(),
                            "-NonInteractive".into(),
                            "-Command".into(),
                        ],
                    }),
                    cwd: Some(dir.clone()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(
            output.stdout.contains("read-only-ok"),
            "stdout={:?} stderr={:?} code={}",
            output.stdout,
            output.stderr,
            output.exit_code
        );
        let _ = env
            .remove(&staged.to_string_lossy(), false, true, None)
            .await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn read_only_cannot_write_a_previously_granted_workspace() {
        if resolve_bash().is_none() {
            return;
        }
        let dir = temp_dir();
        let workspace_write = env_for(&dir, xgrass_sandbox::SandboxMode::WorkspaceWrite);
        workspace_write
            .exec("echo ok > inside.txt", ShellExecOptions::default())
            .await
            .expect("workspace-write bash runs");
        assert!(dir.join("inside.txt").exists());
        drop(workspace_write);

        let read_only = env_for(&dir, xgrass_sandbox::SandboxMode::ReadOnly);
        let _ = read_only
            .exec("echo no > blocked.txt", ShellExecOptions::default())
            .await;
        assert!(
            !dir.join("blocked.txt").exists(),
            "read-only wrote through the standing Low label from workspace-write"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn read_only_git_bash_fails_closed_with_sandbox_unavailable() {
        let Some(bash) = resolve_bash() else {
            return;
        };
        if !bash
            .to_string_lossy()
            .to_ascii_lowercase()
            .contains("\\git\\")
        {
            return;
        }
        let dir = temp_dir();
        let env = env_for(&dir, xgrass_sandbox::SandboxMode::ReadOnly);
        let error = env
            .exec("echo nope", ShellExecOptions::default())
            .await
            .unwrap_err();
        assert_eq!(error.code, ExecutionErrorCode::ShellUnavailable);
        assert!(
            error.message.contains("SANDBOX_UNAVAILABLE")
                && (error.message.contains("MSYS2") || error.message.contains("DLL")),
            "unexpected message: {}",
            error.message
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn confined_shell_exec_captures_output() {
        let dir = temp_dir();
        let env = env_for(&dir, xgrass_sandbox::SandboxMode::WorkspaceWrite);
        let shell = if cfg!(windows) {
            rpi_tools::env::ShellOverride {
                program: std::env::var_os("ComSpec")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("cmd.exe")),
                args: vec!["/d".into(), "/c".into()],
            }
        } else {
            rpi_tools::env::ShellOverride {
                program: PathBuf::from("/bin/sh"),
                args: vec!["-c".into()],
            }
        };
        let output = env
            .exec(
                "echo xgrass-sandbox",
                ShellExecOptions {
                    shell: Some(shell),
                    cwd: Some(dir.clone()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(
            output.stdout.contains("xgrass-sandbox"),
            "stdout={:?} stderr={:?} code={}",
            output.stdout,
            output.stderr,
            output.exit_code
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
