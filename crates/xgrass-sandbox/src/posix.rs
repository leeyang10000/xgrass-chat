//! POSIX process confinement: Bubblewrap, then Landlock on Linux; Seatbelt on
//! macOS. A missing runner fails closed.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use crate::output_decode::StreamDecoder;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::error::ExecError;
use crate::exec::{CommandSpec, ExecOutput};
use crate::mode::SandboxMode;

enum Event {
    Out(Vec<u8>),
    Err(Vec<u8>),
    ClosedOut,
    ClosedErr,
    Exit(i32),
}

/// Spawn one command under an already-wrapped argv. `program`/`args` are the
/// runner invocation produced by [`wrap`]; `spec` contributes cwd and env.
pub async fn exec<OnOut, OnErr>(
    program: &Path,
    args: &[String],
    spec: CommandSpec,
    timeout: Option<Duration>,
    cancel: Option<&CancellationToken>,
    on_stdout: &mut OnOut,
    on_stderr: &mut OnErr,
) -> Result<ExecOutput, ExecError>
where
    OnOut: FnMut(&str) + Send,
    OnErr: FnMut(&str) + Send,
{
    let mut command = tokio::process::Command::new(program);
    command
        .args(args)
        .current_dir(&spec.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // A sandbox runner (`sandbox-exec`, `bwrap`, `landlock-run`) forks the real
    // command, which in turn may fork grandchildren. Put the runner in its own
    // process group so a kill can reach the entire tree.
    #[cfg(unix)]
    command.process_group(0);
    if spec.inherit_env {
        for (key, value) in &spec.env {
            command.env(key, value);
        }
    } else {
        command.env_clear();
        for (key, value) in &spec.env {
            command.env(key, value);
        }
    }

    let mut child = command
        .spawn()
        .map_err(|e| ExecError::spawn(format!("spawn {}: {e}", program.display())))?;
    let pid = child.id();
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| ExecError::spawn("stdout pipe was not created"))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| ExecError::spawn("stderr pipe was not created"))?;

    let (tx, mut rx) = mpsc::unbounded_channel::<Event>();

    let out_tx = tx.clone();
    let out_task = tokio::spawn(async move {
        let mut buffer = [0u8; 8192];
        loop {
            match stdout.read(&mut buffer).await {
                Ok(0) => break,
                Ok(count) => {
                    if out_tx.send(Event::Out(buffer[..count].to_vec())).is_err() {
                        return;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = out_tx.send(Event::ClosedOut);
    });

    let err_tx = tx.clone();
    let err_task = tokio::spawn(async move {
        let mut buffer = [0u8; 8192];
        loop {
            match stderr.read(&mut buffer).await {
                Ok(0) => break,
                Ok(count) => {
                    if err_tx.send(Event::Err(buffer[..count].to_vec())).is_err() {
                        return;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = err_tx.send(Event::ClosedErr);
    });

    let kill = CancellationToken::new();
    let wait_kill = kill.clone();
    let wait_tx = tx.clone();
    let wait_task = tokio::spawn(async move {
        let code = tokio::select! {
            status = child.wait() => status.ok().and_then(|status| status.code()).unwrap_or(-1),
            _ = wait_kill.cancelled() => {
                signal_process_group(pid);
                let _ = child.start_kill();
                child
                    .wait()
                    .await
                    .ok()
                    .and_then(|status| status.code())
                    .unwrap_or(-1)
            }
        };
        let _ = wait_tx.send(Event::Exit(code));
    });
    drop(tx);

    let mut stdout_decoder = StreamDecoder::new();
    let mut stderr_decoder = StreamDecoder::new();
    let mut output = ExecOutput::default();
    let mut closed = 0u8;
    let mut exit: Option<i32> = None;
    let mut cancelled = false;
    let mut timed_out = false;

    let deadline = timeout.map(|duration| Instant::now() + duration);
    let cancel_future = async {
        match cancel {
            Some(token) => token.cancelled().await,
            None => std::future::pending().await,
        }
    };
    tokio::pin!(cancel_future);
    let timeout_future = async {
        match deadline {
            Some(deadline) => tokio::time::sleep_until(deadline.into()).await,
            None => std::future::pending().await,
        }
    };
    tokio::pin!(timeout_future);

    loop {
        if exit.is_some() && closed == 2 {
            break;
        }
        tokio::select! {
            maybe = rx.recv() => {
                let Some(event) = maybe else { break };
                match event {
                    Event::Out(bytes) => {
                        let text = stdout_decoder.push(&bytes);
                        if !text.is_empty() {
                            output.stdout.push_str(&text);
                            on_stdout(&text);
                        }
                    }
                    Event::Err(bytes) => {
                        let text = stderr_decoder.push(&bytes);
                        if !text.is_empty() {
                            output.stderr.push_str(&text);
                            on_stderr(&text);
                        }
                    }
                    Event::ClosedOut => closed += 1,
                    Event::ClosedErr => closed += 1,
                    Event::Exit(code) => exit = Some(code),
                }
            }
            _ = &mut cancel_future, if !cancelled && !timed_out && exit.is_none() => {
                cancelled = true;
                kill.cancel();
            }
            _ = &mut timeout_future, if !cancelled && !timed_out && exit.is_none() => {
                timed_out = true;
                kill.cancel();
            }
            _ = tokio::time::sleep(Duration::from_millis(200)), if exit.is_some() && closed < 2 => {
                // A grandchild may still hold the pipe open; the command itself
                // has exited, so stop waiting for EOF.
                break;
            }
        }
    }

    out_task.abort();
    err_task.abort();
    let _ = out_task.await;
    let _ = err_task.await;

    // Deliver anything the readers queued before the grace cutoff.
    while let Ok(event) = rx.try_recv() {
        match event {
            Event::Out(bytes) => {
                let text = stdout_decoder.push(&bytes);
                if !text.is_empty() {
                    output.stdout.push_str(&text);
                    on_stdout(&text);
                }
            }
            Event::Err(bytes) => {
                let text = stderr_decoder.push(&bytes);
                if !text.is_empty() {
                    output.stderr.push_str(&text);
                    on_stderr(&text);
                }
            }
            _ => {}
        }
    }

    let trailing_stdout = stdout_decoder.finish();
    if !trailing_stdout.is_empty() {
        output.stdout.push_str(&trailing_stdout);
        on_stdout(&trailing_stdout);
    }
    let trailing_stderr = stderr_decoder.finish();
    if !trailing_stderr.is_empty() {
        output.stderr.push_str(&trailing_stderr);
        on_stderr(&trailing_stderr);
    }
    output.exit_code = exit.unwrap_or(-1);

    let _ = wait_task.await;

    if cancelled {
        return Err(ExecError::aborted());
    }
    if timed_out {
        return Err(ExecError::timeout());
    }
    if failed_runner(program, output.exit_code, &output.stderr) {
        return Err(ExecError::runner_failed(format!(
            "sandbox runner {} failed: {}",
            program.display(),
            output.stderr.trim()
        )));
    }
    Ok(output)
}

#[cfg(unix)]
fn signal_process_group(pid: Option<u32>) {
    if let Some(pid) = pid {
        // The runner is spawned as its own group leader (`process_group(0)`),
        // so a negative pid targets the sandbox, the command, and descendants.
        unsafe {
            libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
        }
    }
}

#[cfg(not(unix))]
fn signal_process_group(_pid: Option<u32>) {}

fn failed_runner(program: &Path, exit_code: i32, stderr: &str) -> bool {
    if exit_code == 0 {
        return false;
    }
    let name = program
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    match name {
        "bwrap" => stderr.lines().any(|line| line.contains("bwrap: ")),
        "sandbox-exec" => stderr.lines().any(|line| line.contains("sandbox-exec: ")),
        "landlock-run" => {
            exit_code == 125 && stderr.lines().any(|line| line.contains("landlock-run: "))
        }
        _ => false,
    }
}

pub(crate) fn wrap(
    mode: SandboxMode,
    workspace: &Path,
    temp: Option<&Path>,
    spec: &CommandSpec,
) -> Result<(PathBuf, Vec<String>), ExecError> {
    #[cfg(target_os = "macos")]
    {
        let program = find_program("sandbox-exec")
            .or_else(|| {
                let fixed = PathBuf::from("/usr/bin/sandbox-exec");
                fixed.is_file().then_some(fixed)
            })
            .ok_or_else(|| {
                ExecError::unavailable(
                    "this sandbox mode needs sandbox-exec, which was not found on PATH; refusing to run unconfined",
                )
            })?;
        let profile = seatbelt_profile(mode, workspace, temp);
        let mut args = vec!["-p".to_string(), profile, "--".to_string()];
        args.push(spec.program.to_string_lossy().into_owned());
        args.extend(spec.args.iter().cloned());
        return Ok((program, args));
    }

    #[cfg(not(target_os = "macos"))]
    {
        if let Some(program) = find_program("bwrap") {
            return Ok((program, bwrap_args(mode, workspace, temp, spec)));
        }

        if let Some(program) = find_program("landlock-run") {
            return Ok((program, landlock_args(mode, workspace, temp, spec)));
        }

        Err(ExecError::unavailable(
            "no bubblewrap (bwrap) or landlock-run executable was found on PATH; refusing to run unconfined",
        ))
    }
}

#[cfg(not(target_os = "macos"))]
fn bwrap_args(
    mode: SandboxMode,
    workspace: &Path,
    temp: Option<&Path>,
    spec: &CommandSpec,
) -> Vec<String> {
    let mut args = vec![
        "--ro-bind".into(),
        "/".into(),
        "/".into(),
        "--dev".into(),
        "/dev".into(),
        "--unshare-pid".into(),
        "--proc".into(),
        "/proc".into(),
        "--die-with-parent".into(),
    ];
    if mode == SandboxMode::WorkspaceWrite {
        args.push("--tmpfs".into());
        args.push("/tmp".into());
        let workspace = workspace.to_string_lossy().into_owned();
        args.push("--bind".into());
        args.push(workspace.clone());
        args.push(workspace);
        if let Some(temp) = temp {
            let temp = temp.to_string_lossy().into_owned();
            if !temp.starts_with("/tmp/") && temp != "/tmp" {
                args.push("--bind".into());
                args.push(temp.clone());
                args.push(temp);
            }
        }
    }
    args.push("--".into());
    args.push(spec.program.to_string_lossy().into_owned());
    args.extend(spec.args.iter().cloned());
    args
}

#[cfg(not(target_os = "macos"))]
fn landlock_args(
    mode: SandboxMode,
    workspace: &Path,
    temp: Option<&Path>,
    spec: &CommandSpec,
) -> Vec<String> {
    let mut args = vec!["--ro".into(), "/".into(), "--rw".into(), "/dev/null".into()];
    if mode == SandboxMode::WorkspaceWrite {
        args.extend(["--rw".into(), "/tmp".into()]);
        let workspace = workspace.to_string_lossy().into_owned();
        args.extend(["--rw".into(), workspace]);
        if let Some(temp) = temp {
            args.extend(["--rw".into(), temp.to_string_lossy().into_owned()]);
        }
    }
    args.push("--".into());
    args.push(spec.program.to_string_lossy().into_owned());
    args.extend(spec.args.iter().cloned());
    args
}

#[cfg(target_os = "macos")]
fn seatbelt_profile(mode: SandboxMode, workspace: &Path, temp: Option<&Path>) -> String {
    let mut forms = vec![
        "(version 1)".to_string(),
        "(allow default)".to_string(),
        "(deny file-write*)".to_string(),
        "(allow file-write* (literal \"/dev/null\"))".to_string(),
    ];
    if mode == SandboxMode::WorkspaceWrite {
        let mut roots: Vec<String> = vec![workspace.to_string_lossy().into_owned()];
        let platform_temp = std::env::temp_dir().to_string_lossy().into_owned();
        for shared in ["/tmp", platform_temp.as_str()] {
            let shared = shared.to_string();
            if !roots.contains(&shared) {
                roots.push(shared);
            }
        }
        if let Some(temp) = temp {
            let temp = temp.to_string_lossy().into_owned();
            if !roots.contains(&temp) {
                roots.push(temp);
            }
        }
        let grants = roots
            .iter()
            .map(|root| format!("(subpath {})", sbpl_string(root)))
            .collect::<Vec<_>>()
            .join(" ");
        forms.push(format!("(allow file-write* {grants})"));
    }
    forms.join(" ")
}

#[cfg(target_os = "macos")]
fn sbpl_string(path: &str) -> String {
    format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\""))
}

fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let candidates = std::env::split_paths(&path);
    let names: Vec<String> = if cfg!(windows) {
        vec![name.to_string(), format!("{name}.exe")]
    } else {
        vec![name.to_string()]
    };
    for dir in candidates {
        for candidate in &names {
            let path = dir.join(candidate);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    let fallback = PathBuf::from(name);
    if fallback.is_file() {
        return Some(fallback);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[cfg(not(target_os = "macos"))]
    fn spec() -> CommandSpec {
        CommandSpec {
            program: PathBuf::from("/bin/echo"),
            args: vec!["hello world".into()],
            cwd: PathBuf::from("/tmp"),
            env: HashMap::new(),
            inherit_env: true,
            msys: false,
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn bwrap_read_only_binds_the_root_read_only() {
        let args = bwrap_args(SandboxMode::ReadOnly, Path::new("/work"), None, &spec());
        assert!(args
            .windows(3)
            .any(|window| window == ["--ro-bind", "/", "/"]));
        assert!(args
            .windows(2)
            .any(|window| window == ["--die-with-parent", "--"]));
        assert!(!args.contains(&"--bind".to_string()));
        assert!(args.ends_with(&[
            "--".to_string(),
            "/bin/echo".to_string(),
            "hello world".to_string()
        ]));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn bwrap_workspace_write_adds_the_workspace_and_temp_mount() {
        let args = bwrap_args(
            SandboxMode::WorkspaceWrite,
            Path::new("/work"),
            Some(Path::new("/var/tmp/xgrass-session")),
            &spec(),
        );
        assert!(args
            .windows(3)
            .any(|window| window == ["--bind", "/work", "/work"]));
        assert!(args.windows(3).any(|window| window
            == [
                "--bind",
                "/var/tmp/xgrass-session",
                "/var/tmp/xgrass-session"
            ]));
        assert!(args.windows(2).any(|window| window == ["--tmpfs", "/tmp"]));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn landlock_read_only_grants_dev_null_only() {
        let args = landlock_args(SandboxMode::ReadOnly, Path::new("/work"), None, &spec());
        assert!(args.windows(2).any(|window| window == ["--ro", "/"]));
        assert!(args
            .windows(2)
            .any(|window| window == ["--rw", "/dev/null"]));
        assert_eq!(args.iter().filter(|arg| *arg == "--rw").count(), 1);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn aborting_a_confined_command_returns_quickly() {
        use crate::error::ExecErrorKind;

        let workspace =
            std::env::temp_dir().join(format!("xgrass-sandbox-abort-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&workspace).unwrap();
        let command = CommandSpec {
            program: PathBuf::from("/bin/sh"),
            args: vec!["-c".into(), "sleep 30".into()],
            cwd: workspace.clone(),
            env: HashMap::new(),
            inherit_env: true,
            msys: false,
        };
        // Skip platforms without a usable runner (for example Linux without
        // bwrap/landlock-run); the point is the abort path, not availability.
        let Ok((program, args)) = wrap(SandboxMode::ReadOnly, &workspace, None, &command) else {
            let _ = std::fs::remove_dir_all(&workspace);
            return;
        };
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            token.cancel();
        });
        let started = Instant::now();
        let mut on_stdout = |_: &str| {};
        let mut on_stderr = |_: &str| {};
        let error = exec(
            &program,
            &args,
            command,
            None,
            Some(&cancel),
            &mut on_stdout,
            &mut on_stderr,
        )
        .await
        .unwrap_err();
        assert_eq!(error.kind, ExecErrorKind::Aborted);
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "abort took {:?}",
            started.elapsed()
        );
        let _ = std::fs::remove_dir_all(&workspace);
    }

    #[test]
    fn runner_failure_signatures_are_recognized() {
        assert!(failed_runner(
            Path::new("/usr/bin/bwrap"),
            1,
            "bwrap: setup failed"
        ));
        assert!(!failed_runner(
            Path::new("/usr/bin/bwrap"),
            0,
            "bwrap: setup failed"
        ));
        assert!(!failed_runner(
            Path::new("/usr/bin/bwrap"),
            1,
            "ordinary error"
        ));
        assert!(failed_runner(
            Path::new("/usr/bin/sandbox-exec"),
            1,
            "sandbox-exec: invalid profile"
        ));
        assert!(failed_runner(
            Path::new("/usr/bin/landlock-run"),
            125,
            "landlock-run: kernel does not support Landlock"
        ));
        assert!(!failed_runner(
            Path::new("/usr/bin/landlock-run"),
            1,
            "landlock-run: kernel does not support Landlock"
        ));
    }
}
