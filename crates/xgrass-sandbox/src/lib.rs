//! OS-level file and process confinement for Xgrass.
//!
//! The sandbox mirrors the DeepSeek Harness enforcement split:
//!
//! - a **file fence** in trusted code rejects writes outside the allow-list
//!   (`read-only` denies every mutation, `workspace-write` allows the workspace
//!   and the session-private temp directory);
//! - a **process confine** runs shell commands under the host kernel or a
//!   restricted token so a command cannot write outside the same allow-list.
//!
//! `danger-full-access` bypasses both, exactly like DSH. A confined mode never
//! silently falls back to an unrestricted execution: a missing runner is
//! reported as `SANDBOX_UNAVAILABLE`.

mod containment;
mod error;
mod exec;
mod mode;
pub mod output_decode;

#[cfg(windows)]
mod windows;

#[cfg(not(windows))]
mod posix;

pub use containment::{canonical_key, is_path_under};
pub use error::{ExecError, ExecErrorKind};
pub use exec::{CommandSpec, ExecOutput};
pub use mode::SandboxMode;
#[cfg(windows)]
pub use windows::{file_integrity_rid, match_file_integrity_to_process, process_integrity_rid};

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The per-runtime confinement state. Cloning shares the same OS resources
/// (token, standing ACL grants) so a model picker rebuild does not re-propagate
/// the workspace ACEs.
#[derive(Clone)]
pub struct Sandbox {
    inner: Arc<Inner>,
}

struct Inner {
    mode: SandboxMode,
    workspace: PathBuf,
    temp: Option<PathBuf>,
    /// The file fence's platform-temp allowance (`workspace-write` only),
    /// mirroring DSH `writableRoots`. The Windows process grant still covers
    /// only the private temp directory.
    temp_roots: Vec<PathBuf>,
    #[cfg(windows)]
    windows: Option<windows::WindowsSandbox>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        // Revoke the Windows temp ACE before removing its directory; the
        // standing workspace ACE intentionally survives (it is the reuse
        // cache shared by every runtime on the same workspace).
        #[cfg(windows)]
        {
            drop(self.windows.take());
        }
        if let Some(temp) = self.temp.take() {
            let _ = std::fs::remove_dir_all(temp);
        }
    }
}

/// Create the private temp directory. Some locked-down Windows profiles deny
/// writes to the platform temp even for the current user; fall back to
/// per-user and then workspace-local locations before failing.
fn create_private_temp(workspace: &Path) -> Result<PathBuf, String> {
    let name = format!("xgrass-sandbox-{}", uuid::Uuid::new_v4());
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(raw) = std::env::var_os("XGRASS_SANDBOX_TEMP") {
        let path = PathBuf::from(raw);
        if !path.as_os_str().is_empty() {
            roots.push(path);
        }
    }
    roots.push(std::env::temp_dir());
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join("xgrass-chat").join("tmp"));
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        roots.push(PathBuf::from(home).join(".xgrass-chat").join("tmp"));
    }
    roots.push(workspace.join(".xgrass-chat").join("tmp"));
    create_temp_in(&roots, &name)
}

fn create_temp_in(roots: &[PathBuf], name: &str) -> Result<PathBuf, String> {
    let mut errors = Vec::new();
    for root in roots {
        let dir = root.join(name);
        match std::fs::create_dir_all(&dir) {
            Ok(()) => return Ok(dir),
            Err(error) => errors.push(format!("{}: {error}", dir.display())),
        }
    }
    Err(format!("create sandbox temp failed: {}", errors.join("; ")))
}

impl Sandbox {
    /// Prepare confinement for `workspace`. Read-only needs no writable temp;
    /// workspace-write creates one private directory for this runtime.
    pub fn new(mode: SandboxMode, workspace: &Path) -> Result<Self, String> {
        let workspace = canonical_key(workspace);
        let temp = match mode {
            SandboxMode::WorkspaceWrite => Some(create_private_temp(&workspace)?),
            _ => None,
        };
        let temp_roots = if mode == SandboxMode::WorkspaceWrite {
            #[allow(unused_mut)]
            let mut roots = vec![canonical_key(&std::env::temp_dir())];
            #[cfg(unix)]
            {
                let tmp = canonical_key(Path::new("/tmp"));
                if !roots.contains(&tmp) {
                    roots.push(tmp);
                }
            }
            roots
        } else {
            Vec::new()
        };

        #[cfg(windows)]
        let windows = match mode {
            SandboxMode::DangerFullAccess => None,
            _ => Some(windows::WindowsSandbox::new(
                mode,
                &workspace,
                temp.as_deref(),
            )?),
        };

        Ok(Self {
            inner: Arc::new(Inner {
                mode,
                workspace,
                temp,
                temp_roots,
                #[cfg(windows)]
                windows,
            }),
        })
    }

    pub fn mode(&self) -> SandboxMode {
        self.inner.mode
    }

    pub fn workspace(&self) -> &Path {
        &self.inner.workspace
    }

    pub fn temp_dir(&self) -> Option<&Path> {
        self.inner.temp.as_deref()
    }

    pub fn is_confined(&self) -> bool {
        self.inner.mode != SandboxMode::DangerFullAccess
    }

    /// The file fence. Returns the refusal message DSH uses so the model sees
    /// the same shape: `cannot write "<path>": file access denied under <mode> mode`.
    pub fn check_write(&self, path: &Path) -> Result<(), String> {
        match self.inner.mode {
            SandboxMode::DangerFullAccess => Ok(()),
            SandboxMode::ReadOnly => Err(denied(path, self.inner.mode)),
            SandboxMode::WorkspaceWrite => {
                let target = canonical_key(path);
                if is_path_under(&target, &self.inner.workspace)
                    || self
                        .inner
                        .temp
                        .as_deref()
                        .is_some_and(|temp| is_path_under(&target, temp))
                    || self
                        .inner
                        .temp_roots
                        .iter()
                        .any(|root| is_path_under(&target, root))
                {
                    Ok(())
                } else {
                    Err(denied(path, self.inner.mode))
                }
            }
        }
    }

    /// Wrap one already-resolved argv so the child runs under the current
    /// confinement. `danger-full-access` has no wrapped form: the caller spawns
    /// the command verbatim. Windows has no argv runner today (it uses a
    /// restricted token), so confined calls fail closed here.
    pub fn confine(&self, spec: &CommandSpec) -> Result<(PathBuf, Vec<String>), ExecError> {
        if self.inner.mode == SandboxMode::DangerFullAccess {
            return Err(ExecError::unavailable(
                "danger-full-access is executed by the inner environment",
            ));
        }
        #[cfg(windows)]
        {
            let _ = spec;
            Err(ExecError::unavailable(
                "this sandbox mode on Windows has no argv wrapper; refusing to run unconfined",
            ))
        }
        #[cfg(not(windows))]
        {
            posix::wrap(
                self.inner.mode,
                &self.inner.workspace,
                self.inner.temp.as_deref(),
                spec,
            )
        }
    }

    /// Run one command under the current mode. `danger-full-access` is handled
    /// by the caller (the inner environment's own spawn is used verbatim).
    pub async fn exec<OnOut, OnErr>(
        &self,
        spec: CommandSpec,
        timeout: Option<std::time::Duration>,
        cancel: Option<&tokio_util::sync::CancellationToken>,
        on_stdout: &mut OnOut,
        on_stderr: &mut OnErr,
    ) -> Result<ExecOutput, ExecError>
    where
        OnOut: FnMut(&str) + Send,
        OnErr: FnMut(&str) + Send,
    {
        if self.inner.mode == SandboxMode::DangerFullAccess {
            return Err(ExecError::unavailable(
                "danger-full-access is executed by the inner environment",
            ));
        }
        #[cfg(windows)]
        {
            let mode = self.inner.mode;
            let sandbox = self
                .inner
                .windows
                .as_ref()
                .ok_or_else(|| ExecError::unavailable("Windows sandbox was not initialized"))?;
            windows::exec(sandbox, mode, spec, timeout, cancel, on_stdout, on_stderr).await
        }
        #[cfg(not(windows))]
        {
            let (program, args) = self.confine(&spec)?;
            posix::exec(&program, &args, spec, timeout, cancel, on_stdout, on_stderr).await
        }
    }
}

fn denied(path: &Path, mode: SandboxMode) -> String {
    format!(
        "cannot write \"{}\": file access denied under {} mode",
        path.display(),
        mode.as_str()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_workspace() -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("xgrass-sandbox-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn read_only_denies_every_write() {
        let dir = temp_workspace();
        let sandbox = Sandbox::new(SandboxMode::ReadOnly, &dir).unwrap();
        let inside = dir.join("note.txt");
        let outside = std::env::temp_dir().join("xgrass-outside.txt");
        assert!(sandbox.check_write(&inside).is_err());
        assert!(sandbox.check_write(&outside).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn workspace_write_allows_the_workspace_and_private_temp() {
        let dir = temp_workspace();
        let sandbox = Sandbox::new(SandboxMode::WorkspaceWrite, &dir).unwrap();
        assert!(sandbox.check_write(&dir.join("nested/new.txt")).is_ok());
        assert!(sandbox
            .check_write(&sandbox.temp_dir().unwrap().join("x"))
            .is_ok());
        let outside = std::env::temp_dir()
            .parent()
            .unwrap_or_else(|| Path::new("/"))
            .join(format!("xgrass-not-writable-{}", uuid::Uuid::new_v4()));
        assert!(sandbox.check_write(&outside).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn full_access_never_denies() {
        let dir = temp_workspace();
        let sandbox = Sandbox::new(SandboxMode::DangerFullAccess, &dir).unwrap();
        assert!(sandbox.check_write(Path::new("C:/anywhere")).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn private_temp_falls_back_when_a_root_is_unusable() {
        let dir = temp_workspace();
        let blocked = dir.join("not-a-directory");
        std::fs::write(&blocked, "x").unwrap();
        let fallback = dir.join("fallback");
        let created = create_temp_in(&[blocked, fallback.clone()], "xgrass-sandbox-test").unwrap();
        assert!(created.starts_with(&fallback));
        assert!(created.is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn shell_spec(cwd: &Path) -> CommandSpec {
        CommandSpec {
            program: PathBuf::from("/bin/sh"),
            args: vec!["-c".into(), "true".into()],
            cwd: cwd.to_path_buf(),
            env: Default::default(),
            inherit_env: true,
            msys: false,
        }
    }

    #[cfg(unix)]
    #[test]
    fn confine_wraps_the_shell_argv_with_a_runner() {
        let dir = temp_workspace();
        let sandbox = Sandbox::new(SandboxMode::WorkspaceWrite, &dir).unwrap();
        match sandbox.confine(&shell_spec(&dir)) {
            Ok((program, args)) => {
                let name = program
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or_default();
                assert!(
                    matches!(name, "sandbox-exec" | "bwrap" | "landlock-run"),
                    "runner={name}"
                );
                assert!(
                    args.ends_with(&[
                        "--".to_string(),
                        "/bin/sh".to_string(),
                        "-c".to_string(),
                        "true".to_string()
                    ]),
                    "args={args:?}"
                );
            }
            // A host without a confinement runner must fail closed.
            Err(error) => assert_eq!(error.kind, ExecErrorKind::Unavailable),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn full_access_has_no_confined_argv() {
        let dir = temp_workspace();
        let sandbox = Sandbox::new(SandboxMode::DangerFullAccess, &dir).unwrap();
        let error = sandbox.confine(&shell_spec(&dir)).unwrap_err();
        assert_eq!(error.kind, ExecErrorKind::Unavailable);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
