//! Shell tools: one-shot `bash -c` and `pwsh -Command`.

use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::host::{ExecutionErrorCode, ShellExecOptions, ShellOverride};
use crate::llm::{ContentBlock, ToolSchema};
use crate::tool::{Tool, ToolContext, ToolErrorInfo, ToolOutcome};

const DEFAULT_TIMEOUT_MS: u64 = 120_000;
const MAX_TIMEOUT_MS: u64 = 600_000;
const MAX_OUTPUT_BYTES: usize = 64 * 1024;

/// `bash` tool.
pub struct BashTool {
    jobs: Option<std::sync::Arc<crate::jobs::JobRegistry>>,
}

/// `pwsh` tool.
pub struct PwshTool {
    jobs: Option<std::sync::Arc<crate::jobs::JobRegistry>>,
}

impl BashTool {
    /// Build the tool, optionally backed by a jobs registry.
    pub fn new(jobs: Option<std::sync::Arc<crate::jobs::JobRegistry>>) -> Self {
        Self { jobs }
    }
}

impl Default for BashTool {
    fn default() -> Self {
        Self::new(None)
    }
}

impl PwshTool {
    /// Build the tool, optionally backed by a jobs registry.
    pub fn new(jobs: Option<std::sync::Arc<crate::jobs::JobRegistry>>) -> Self {
        Self { jobs }
    }
}

impl Default for PwshTool {
    fn default() -> Self {
        Self::new(None)
    }
}

#[async_trait]
impl Tool for BashTool {
    fn schema(&self) -> ToolSchema {
        shell_schema(
            "bash",
            "Execute a bash command (`bash -c`) and return its stdout/stderr. Each call runs in a fresh shell; pass `workdir` instead of using `cd`. Do not use it to read or edit files (use `read`, `grep`, `glob`, `edit`); use it for builds, tests, git inspection and scripts. Avoid interactive commands; set `timeoutMs` for slow builds. Long output is truncated to its tail; the full output is saved to a file whose path is reported when available. Provide `description` before `command` in the arguments. Commands may run under a file sandbox; a blocked file operation is reported as `[sandbox: file access denied under <mode> mode]`, a policy denial: do not retry another way.",
            self.jobs.is_some(),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        run_shell(ctx, &args, ShellKind::Bash, self.jobs.clone()).await
    }
}

#[async_trait]
impl Tool for PwshTool {
    fn schema(&self) -> ToolSchema {
        shell_schema(
            "pwsh",
            "Execute a PowerShell command (`pwsh -Command`) and return its stdout/stderr. Each call runs in a fresh pwsh process; pass `workdir` instead of using `cd`. Paths use native Windows form (`C:\\...`); read environment variables with `$env:NAME`. Do not use it to read or edit files (use `read`, `grep`, `glob`, `edit`); use it for builds, tests, git inspection and scripts. Avoid interactive commands; set `timeoutMs` for slow builds. Long output is truncated to its tail; the full output is saved to a file whose path is reported when available. Provide `description` before `command` in the arguments. On Windows a force-killed command settles as `[exit code: 1]` without a signal marker; treat it as an interruption, not a command failure. Commands may run under a file sandbox; a blocked file operation is reported as `[sandbox: file access denied under <mode> mode]`, a policy denial: do not retry another way.",
            self.jobs.is_some(),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        run_shell(ctx, &args, ShellKind::Pwsh, self.jobs.clone()).await
    }
}

fn shell_schema(name: &str, description: &str, with_jobs: bool) -> ToolSchema {
    let mut parameters = json!({
        "type": "object",
        "properties": {
            "description": { "type": "string", "description": "Clear, concise description of what this command does in active voice, 5-10 words (shown in the UI)." },
            "command": { "type": "string", "description": if name == "bash" { "The bash command to execute." } else { "The PowerShell command to execute." } },
            "timeoutMs": { "type": "number", "description": "Timeout in milliseconds. The executor applies its configured default and cap; on expiry the command moves to the background as a job instead of being killed." },
            "workdir": { "type": "string", "description": "Working directory for this command. Defaults to the session workspace; a relative path is resolved against it." },
            "sandbox_permissions": { "type": "string", "enum": ["read-only", "workspace-write", "danger-full-access"], "description": "Request a stronger sandbox mode for this call. A request at or below the current mode is a no-op; a stronger mode requires user approval and a non-empty justification." },
            "justification": { "type": "string", "description": "One-sentence reason shown to the user when requesting stronger sandbox permissions." }
        },
        "required": ["description", "command"]
    });
    if with_jobs {
        parameters["properties"]["run_in_background"] = json!({
            "type": "boolean",
            "description": "Run in the background and return a job id immediately (collect with job_output, stop with job_kill). No timeout applies."
        });
    }
    ToolSchema::new(name, description, parameters)
}

enum ShellKind {
    Bash,
    Pwsh,
}

async fn run_shell(
    ctx: &ToolContext,
    args: &Value,
    kind: ShellKind,
    jobs: Option<std::sync::Arc<crate::jobs::JobRegistry>>,
) -> ToolOutcome {
    let name = match kind {
        ShellKind::Bash => "bash",
        ShellKind::Pwsh => "pwsh",
    };
    let description = args.get("description").and_then(Value::as_str);
    if description.is_none() {
        return ToolOutcome::failure(name, "INVALID_ARGUMENTS", "missing description");
    }
    let Some(command) = args.get("command").and_then(Value::as_str) else {
        return ToolOutcome::failure(name, "INVALID_ARGUMENTS", "missing command");
    };
    let run_in_background = args
        .get("run_in_background")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if run_in_background && jobs.is_none() {
        return ToolOutcome::failure(
            name,
            "JOBS_UNAVAILABLE",
            "background jobs are not available in this build",
        );
    }
    let timeout_ms = args
        .get("timeoutMs")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_TIMEOUT_MS)
        .clamp(1, MAX_TIMEOUT_MS);
    let cwd = args
        .get("workdir")
        .and_then(Value::as_str)
        .map(|workdir| ctx.host.absolute_path(workdir))
        .unwrap_or_else(|| ctx.cwd.clone());

    let shell = match kind {
        ShellKind::Bash => match resolve_bash() {
            Some(program) => ShellOverride {
                program: program.to_string_lossy().into_owned(),
                args: vec!["-c".into()],
            },
            None => {
                return ToolOutcome::failure(
                    name,
                    "SHELL_UNAVAILABLE",
                    "bash was not found on this host",
                )
            }
        },
        ShellKind::Pwsh => {
            let program = resolve_pwsh();
            ShellOverride {
                program: program.to_string_lossy().into_owned(),
                args: vec![
                    "-NoLogo".into(),
                    "-NoProfile".into(),
                    "-NonInteractive".into(),
                    "-Command".into(),
                ],
            }
        }
    };

    if let Some(registry) = jobs {
        let label = format!("{}: {command}", description.unwrap_or("shell command"));
        let shell_handle = ctx.shell.clone();
        let shell_override = shell.clone();
        let command = command.to_string();
        let job_cwd = cwd.clone();
        let job = registry.start_with_cancel(name, &label, ctx.cancel.clone(), move |job| {
            let out_job = job.clone();
            let err_job = job.clone();
            let shell_handle = shell_handle.clone();
            let shell_override = shell_override.clone();
            let command = command.clone();
            let cwd = job_cwd.clone();
            let cancel = job.cancel_token();
            async move {
                let result = shell_handle
                    .exec(
                        &command,
                        ShellExecOptions {
                            shell: Some(shell_override),
                            cwd: Some(cwd),
                            env: Vec::new(),
                            inherit_env: true,
                            timeout: None,
                            cancel: Some(cancel),
                            on_stdout: Some(std::sync::Arc::new(move |text: &str| {
                                out_job.append_output(text)
                            })),
                            on_stderr: Some(std::sync::Arc::new(move |text: &str| {
                                err_job.append_output(text)
                            })),
                        },
                    )
                    .await;
                match result {
                    Ok(output) => crate::jobs::JobCompletion {
                        status: if output.exit_code == 0 {
                            crate::jobs::JobStatus::Completed
                        } else {
                            crate::jobs::JobStatus::Failed
                        },
                        cause: crate::jobs::JobCause::Producer,
                        exit_code: Some(output.exit_code),
                        output_tail: String::new(),
                    },
                    Err(error) => crate::jobs::JobCompletion {
                        status: crate::jobs::JobStatus::Failed,
                        cause: crate::jobs::JobCause::Producer,
                        exit_code: None,
                        output_tail: format!("\n[error: {}]", error.message),
                    },
                }
            }
        });

        if run_in_background {
            // Returning the job id is not a consuming read: the owner must still
            // be notified when the job settles (DSH completion wakeup).
            return ToolOutcome::success(
                serde_json::to_string_pretty(&json!({
                    "kind": "background",
                    "cwd": cwd.to_string_lossy().replace('\\', "/"),
                    "jobId": job.id(),
                }))
                .unwrap_or_default(),
            );
        }

        let cancel = ctx.cancel.clone();
        let cancelled = async {
            match &cancel {
                Some(token) => token.cancelled().await,
                None => std::future::pending().await,
            }
        };
        tokio::pin!(cancelled);
        tokio::select! {
            _ = job.wait_timeout(Duration::from_millis(timeout_ms)) => {}
            _ = &mut cancelled => {
                // Stop (or a model switch) must unblock this tool now, not
                // after the timeout. Kill the job's process tree and return.
                job.mark_awaited();
                let _ = registry.kill(job.id(), false);
                job.wait_timeout(Duration::from_millis(500)).await;
                return ToolOutcome::failure(name, "ABORTED", "command aborted");
            }
        }
        if !job.is_terminal() {
            let output = job.peek_tail(MAX_OUTPUT_BYTES);
            job.consume_all();
            return ToolOutcome::success(
                serde_json::to_string_pretty(&json!({
                    "kind": "promoted",
                    "cwd": cwd.to_string_lossy().replace('\\', "/"),
                    "jobId": job.id(),
                    "timeoutMs": timeout_ms,
                    "output": output,
                }))
                .unwrap_or_default(),
            );
        }
        job.mark_awaited();
        let (text, _) = job.read_new_output();
        let exit_code = job.snapshot()["exitCode"].as_i64().unwrap_or(1) as i32;
        return format_shell_outcome(ctx, name, text, exit_code).await;
    }

    let output = ctx
        .shell
        .exec(
            command,
            ShellExecOptions {
                shell: Some(shell),
                cwd: Some(cwd),
                inherit_env: true,
                timeout: Some(Duration::from_millis(timeout_ms)),
                cancel: ctx.cancel.clone(),
                ..Default::default()
            },
        )
        .await;

    match output {
        Ok(output) => {
            let mut combined = output.stdout.clone();
            if !output.stderr.is_empty() {
                if !combined.is_empty() && !combined.ends_with('\n') {
                    combined.push('\n');
                }
                combined.push_str(&output.stderr);
            }
            format_shell_outcome(ctx, name, combined, output.exit_code).await
        }
        Err(error) => {
            let code = match error.code {
                ExecutionErrorCode::ShellUnavailable => "SHELL_UNAVAILABLE",
                ExecutionErrorCode::Aborted => "ABORTED",
                ExecutionErrorCode::Timeout => "TIMEOUT",
                ExecutionErrorCode::SpawnError => "SPAWN_FAILED",
            };
            ToolOutcome::failure(name, code, error.message)
        }
    }
}

async fn format_shell_outcome(
    ctx: &ToolContext,
    name: &str,
    combined: String,
    exit_code: i32,
) -> ToolOutcome {
    let mut text = if combined.len() > MAX_OUTPUT_BYTES {
        let mut start = combined.len() - MAX_OUTPUT_BYTES;
        while start < combined.len() && !combined.is_char_boundary(start) {
            start += 1;
        }
        let tail = &combined[start..];
        let mut note = String::new();
        if let Ok(path) = ctx.host.create_temp_file().await {
            if ctx
                .host
                .write_file(&path.to_string_lossy(), combined.as_bytes())
                .await
                .is_ok()
            {
                note = format!(
                    "\n\nFull output: {}",
                    path.to_string_lossy().replace('\\', "/")
                );
            }
        }
        format!("{tail}{note}")
    } else {
        combined
    };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!("[exit code: {exit_code}]"));
    if exit_code != 0 {
        ToolOutcome {
            content: vec![ContentBlock::text(text)],
            is_error: true,
            error: Some(
                ToolErrorInfo::new(name, "EXIT_CODE")
                    .with_reason(format!("command exited with {exit_code}")),
            ),
            meta: None,
            additional_context: None,
            conclude_turn: false,
            log_events: Vec::new(),
        }
    } else {
        ToolOutcome::success(text)
    }
}

/// Locate bash: `XGRASS_BASH_PATH`, then Git-for-Windows locations or `bash` on PATH.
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

/// Locate `pwsh`, falling back to Windows PowerShell.
pub fn resolve_pwsh() -> PathBuf {
    let names = if cfg!(windows) {
        vec!["pwsh.exe", "powershell.exe"]
    } else {
        vec!["pwsh", "powershell"]
    };
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            for name in &names {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return candidate;
                }
            }
        }
    }
    if cfg!(windows) {
        if let Some(root) = std::env::var_os("SystemRoot") {
            let path = PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
            if path.is_file() {
                return path;
            }
        }
    }
    PathBuf::from(if cfg!(windows) { "pwsh.exe" } else { "pwsh" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{StdHostFs, StdHostShell};
    use std::sync::Arc;

    #[tokio::test]
    async fn bash_runs_a_fresh_command_and_reports_the_exit_code() {
        if resolve_bash().is_none() {
            return;
        }
        let root = std::env::temp_dir().join(format!("xgrass-shell-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let ctx = ToolContext {
            call_id: "c".into(),
            cwd: root.clone(),
            host: Arc::new(StdHostFs::new(&root)),
            shell: Arc::new(StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        };
        let outcome = BashTool::new(None)
            .execute(
                &ctx,
                json!({ "description": "say hello", "command": "echo hello" }),
            )
            .await;
        let text = outcome.content[0].as_text().unwrap();
        assert!(text.contains("hello"), "{text}");
        assert!(text.contains("[exit code: 0]"), "{text}");
        let outcome = BashTool::new(None)
            .execute(&ctx, json!({ "description": "fail", "command": "exit 3" }))
            .await;
        assert!(outcome.is_error);
        assert_eq!(outcome.error.unwrap().code, "EXIT_CODE");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn shell_tool_descriptions_steer_file_work_to_file_tools() {
        assert!(BashTool::default()
            .schema()
            .description
            .contains("Do not use it to read or edit files"));
        assert!(PwshTool::default()
            .schema()
            .description
            .contains("Do not use it to read or edit files"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn aborting_a_foreground_job_is_fast_and_reports_aborted() {
        if resolve_bash().is_none() {
            return;
        }
        let root = std::env::temp_dir().join(format!("xgrass-shell-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let registry = crate::jobs::JobRegistry::new(None);
        let cancel = tokio_util::sync::CancellationToken::new();
        let token = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            token.cancel();
        });
        let ctx = ToolContext {
            call_id: "c".into(),
            cwd: root.clone(),
            host: Arc::new(StdHostFs::new(&root)),
            shell: Arc::new(StdHostShell::default()),
            cancel: Some(cancel),
            plan_mode: false,
        };
        let started = std::time::Instant::now();
        let outcome = BashTool::new(Some(registry))
            .execute(
                &ctx,
                json!({ "description": "wait forever", "command": "sleep 30" }),
            )
            .await;
        assert!(outcome.is_error);
        assert_eq!(outcome.error.unwrap().code, "ABORTED");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "abort took {:?}",
            started.elapsed()
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
