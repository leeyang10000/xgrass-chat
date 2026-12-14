//! Per-task Playwright browser: install, readiness and MCP launch config.
//!
//! The browser is a worker-only capability. `@playwright/mcp` is pinned and
//! installed with the app's own Node under `data_dir/runtime/browser-mcp`;
//! Chromium lives under `data_dir/runtime/browsers`. Every task gets its own
//! `McpManager` (see `subagent_backend`), so two concurrent tasks never share
//! cookies, downloads or a browser process.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tracing::{info, warn};
use xgrass_harness::mcp::{McpServerConfig, McpTransport};

use crate::runtime::{ensure_node_runtime, find_named_file, RuntimeLayout};

/// Pinned Playwright MCP release.
///
/// Upgrade procedure:
/// 1. `npm view @playwright/mcp version` and read its README `--help`.
/// 2. Re-check the flags used in [`playwright_config`] (especially
///    `--isolated`, `--headless`, `--output-dir`, `--executable-path`).
/// 3. Bump the constant and `BROWSER_MCP_MARKER`; the marker forces a reinstall
///    on the next start because Chromium is pinned with the package.
/// 4. Run `cargo test -p xgrass-core browser` and one real browser task on all
///    three platforms.
pub const PLAYWRIGHT_MCP_VERSION: &str = "0.0.87";

const BROWSER_MCP_MARKER: &str = ".browser-mcp-ready";
const BROWSER_DIR_NAME: &str = "browser-mcp";
const BROWSERS_DIR_NAME: &str = "browsers";
/// Maximum live per-task browsers. Each Chromium costs hundreds of MB.
pub const MAX_LIVE_BROWSERS: usize = 2;

/// Everything the browser needs under `data_dir/runtime`.
#[derive(Clone, Debug)]
pub struct BrowserLayout {
    pub runtime_root: PathBuf,
    pub mcp_dir: PathBuf,
    pub browsers_dir: PathBuf,
}

impl BrowserLayout {
    pub fn for_data_dir(data_dir: &Path) -> Self {
        let runtime_root = RuntimeLayout::for_data_dir(data_dir).root;
        Self {
            mcp_dir: runtime_root.join(BROWSER_DIR_NAME),
            browsers_dir: runtime_root.join(BROWSERS_DIR_NAME),
            runtime_root,
        }
    }

    fn marker(&self) -> PathBuf {
        self.mcp_dir.join(BROWSER_MCP_MARKER)
    }

    fn cli_js(&self) -> PathBuf {
        self.mcp_dir.join("node_modules/@playwright/mcp/cli.js")
    }
}

/// The public readiness view used by Settings and by `spawn_task`.
#[derive(Clone, Debug, Default)]
pub struct BrowserStatus {
    /// `not-installed`, `installing`, `ready` or `failed`.
    pub state: &'static str,
    pub version: Option<String>,
    pub reason: Option<String>,
}

impl BrowserStatus {
    pub fn ready(&self) -> bool {
        self.state == "ready"
    }

    pub fn view(&self) -> Value {
        json!({
            "state": self.state,
            "ready": self.ready(),
            "version": self.version,
            "reason": self.reason,
        })
    }
}

#[derive(Clone, Debug)]
enum InstallState {
    Idle,
    Installing,
    Ready,
    Failed(String),
}

/// Process-wide install state plus the install entry point.
pub struct BrowserRuntime {
    data_dir: PathBuf,
    layout: BrowserLayout,
    state: Mutex<InstallState>,
    installing: AtomicBool,
    /// Live per-task browsers, process-wide so a runtime rebuild cannot reset
    /// the concurrency cap.
    active_tasks: std::sync::atomic::AtomicUsize,
}

impl BrowserRuntime {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
            layout: BrowserLayout::for_data_dir(data_dir),
            state: Mutex::new(InstallState::Idle),
            installing: AtomicBool::new(false),
            active_tasks: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Reserve one live-browser slot. Returns false at the cap.
    pub fn try_reserve_slot(&self) -> bool {
        self.active_tasks
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |count| {
                (count < MAX_LIVE_BROWSERS).then_some(count + 1)
            })
            .is_ok()
    }

    pub fn release_slot(&self) {
        let _ = self
            .active_tasks
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |count| {
                Some(count.saturating_sub(1))
            });
    }

    pub fn active_tasks(&self) -> usize {
        self.active_tasks.load(Ordering::SeqCst)
    }

    pub fn layout(&self) -> &BrowserLayout {
        &self.layout
    }

    /// Current status. A configured `executablePath` makes the bundled
    /// Chromium optional, but the MCP package itself is still required.
    pub fn status(&self, executable_path: Option<&str>) -> BrowserStatus {
        let state = self.state.lock().expect("browser state lock").clone();
        match state {
            InstallState::Installing => BrowserStatus {
                state: "installing",
                version: Some(PLAYWRIGHT_MCP_VERSION.into()),
                reason: None,
            },
            InstallState::Failed(reason) => BrowserStatus {
                state: "failed",
                version: Some(PLAYWRIGHT_MCP_VERSION.into()),
                reason: Some(reason),
            },
            InstallState::Ready => BrowserStatus {
                state: "ready",
                version: Some(PLAYWRIGHT_MCP_VERSION.into()),
                reason: None,
            },
            InstallState::Idle => {
                if self.is_installed(executable_path) {
                    BrowserStatus {
                        state: "ready",
                        version: Some(PLAYWRIGHT_MCP_VERSION.into()),
                        reason: None,
                    }
                } else {
                    BrowserStatus {
                        state: "not-installed",
                        version: Some(PLAYWRIGHT_MCP_VERSION.into()),
                        reason: None,
                    }
                }
            }
        }
    }

    fn is_installed(&self, executable_path: Option<&str>) -> bool {
        let marker_ok = std::fs::read_to_string(self.layout.marker())
            .map(|value| value.trim() == PLAYWRIGHT_MCP_VERSION)
            .unwrap_or(false);
        if !marker_ok || !self.layout.cli_js().is_file() {
            return false;
        }
        if executable_path
            .map(str::trim)
            .is_some_and(|path| !path.is_empty())
        {
            return true;
        }
        self.has_browser_build()
    }

    fn has_browser_build(&self) -> bool {
        std::fs::read_dir(&self.layout.browsers_dir)
            .map(|mut entries| entries.next().is_some())
            .unwrap_or(false)
    }

    pub fn node_binary(&self) -> Result<PathBuf, String> {
        let layout = RuntimeLayout::for_data_dir(&self.data_dir);
        ensure_node_runtime(&layout)
    }

    /// Resolve the bundled Node without triggering an install. Used when
    /// building a task's server config, where a missing runtime must be a clear
    /// error instead of a long download inside task startup.
    fn installed_node(&self) -> Result<PathBuf, String> {
        let layout = RuntimeLayout::for_data_dir(&self.data_dir);
        crate::runtime::find_executable(&layout.node_dir, "node").ok_or_else(|| {
            format!(
                "the bundled Node runtime is not installed yet ({})",
                layout.node_dir.display()
            )
        })
    }

    fn npm_cli(&self) -> Result<PathBuf, String> {
        let layout = RuntimeLayout::for_data_dir(&self.data_dir);
        find_named_file(&layout.node_dir, "npm-cli.js").ok_or_else(|| {
            "bundled npm CLI (npm-cli.js) is missing; reinstall the Node runtime".into()
        })
    }

    /// Start the install in the background. No-op while installing or once
    /// ready. The status view is the progress channel; a failure also emits an
    /// error event so it is visible without opening Settings.
    pub fn spawn_install(
        self: &Arc<Self>,
        events: tokio::sync::broadcast::Sender<crate::events::ChatEvent>,
        executable_path: Option<String>,
    ) {
        if self
            .installing
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let already = self.is_installed(executable_path.as_deref());
        if already {
            self.installing.store(false, Ordering::SeqCst);
            *self.state.lock().expect("browser state lock") = InstallState::Ready;
            return;
        }
        *self.state.lock().expect("browser state lock") = InstallState::Installing;
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            let result = runtime.install_blocking(executable_path.as_deref());
            runtime.installing.store(false, Ordering::SeqCst);
            match result {
                Ok(()) => {
                    *runtime.state.lock().expect("browser state lock") = InstallState::Ready;
                    info!(version = PLAYWRIGHT_MCP_VERSION, "browser MCP is ready");
                }
                Err(error) => {
                    warn!("browser MCP install failed: {error}");
                    *runtime.state.lock().expect("browser state lock") =
                        InstallState::Failed(error.clone());
                    let _ = events.send(crate::events::ChatEvent::Error {
                        message: format!("浏览器组件安装失败：{error}"),
                        log_path: None,
                    });
                }
            }
        });
    }

    /// Blocking install. Public for tests and the blocking installer.
    pub fn install_blocking(&self, executable_path: Option<&str>) -> Result<(), String> {
        std::fs::create_dir_all(&self.layout.mcp_dir)
            .map_err(|error| format!("create {}: {error}", self.layout.mcp_dir.display()))?;
        let node = self.node_binary()?;
        let npm = self.npm_cli()?;
        let package = format!("@playwright/mcp@{PLAYWRIGHT_MCP_VERSION}");

        let output = Command::new(&node)
            .arg(&npm)
            .args([
                "install",
                "--no-audit",
                "--no-fund",
                "--prefix",
                self.layout.mcp_dir.to_string_lossy().as_ref(),
                &package,
            ])
            .env("PLAYWRIGHT_BROWSERS_PATH", &self.layout.browsers_dir)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("run npm install: {error}"))?;
        if !output.status.success() {
            return Err(command_error("npm install", &output));
        }
        if !self.layout.cli_js().is_file() {
            return Err(format!(
                "@playwright/mcp CLI missing at {} after install",
                self.layout.cli_js().display()
            ));
        }

        if executable_path
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .is_none()
        {
            let playwright_cli = self.layout.mcp_dir.join("node_modules/playwright/cli.js");
            if !playwright_cli.is_file() {
                return Err(format!(
                    "Playwright CLI missing at {}",
                    playwright_cli.display()
                ));
            }
            let output = Command::new(&node)
                .arg(&playwright_cli)
                .args(["install", "chromium"])
                .env("PLAYWRIGHT_BROWSERS_PATH", &self.layout.browsers_dir)
                .stdin(Stdio::null())
                .output()
                .map_err(|error| format!("run playwright install: {error}"))?;
            if !output.status.success() {
                return Err(command_error("playwright install chromium", &output));
            }
        }

        self.verify_launch(&node, executable_path)?;
        std::fs::write(self.layout.marker(), PLAYWRIGHT_MCP_VERSION)
            .map_err(|error| format!("write browser marker: {error}"))?;
        Ok(())
    }

    /// Launch once and close. Linux reports missing shared libraries here;
    /// keep the library name so Settings can tell the user which package to
    /// install instead of forcing a blind retry.
    fn verify_launch(&self, node: &Path, executable_path: Option<&str>) -> Result<(), String> {
        let script = self.layout.mcp_dir.join("xgrass-browser-check.mjs");
        std::fs::write(
            &script,
            r#"import { chromium } from "playwright";
const executablePath = process.argv[2] || undefined;
const browser = await chromium.launch({ headless: true, executablePath });
await browser.close();
"#,
        )
        .map_err(|error| format!("write browser check: {error}"))?;
        let mut command = Command::new(node);
        command
            .arg(&script)
            .env("PLAYWRIGHT_BROWSERS_PATH", &self.layout.browsers_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(path) = executable_path
            .map(str::trim)
            .filter(|path| !path.is_empty())
        {
            command.arg(path);
        }
        let output = command
            .output()
            .map_err(|error| format!("run browser self-check: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        Err(explain_launch_failure(&output.stderr, &output.stdout))
    }

    /// MCP server config for one task. `task_dir` is the task workspace; the
    /// output directory is `tasks/{id}/browser`.
    pub fn playwright_config(
        &self,
        task_dir: &Path,
        headless: bool,
        executable_path: Option<&str>,
    ) -> Result<McpServerConfig, String> {
        let node = self.installed_node()?;
        let cli = self.layout.cli_js();
        if !cli.is_file() {
            return Err(format!(
                "browser components are not installed (missing {})",
                cli.display()
            ));
        }
        let output_dir = task_dir.join("browser");
        std::fs::create_dir_all(&output_dir)
            .map_err(|error| format!("create {}: {error}", output_dir.display()))?;
        let headless = headless || !has_display();
        let mut args = vec![
            cli.to_string_lossy().into_owned(),
            "--isolated".into(),
            "--output-dir".into(),
            output_dir.to_string_lossy().into_owned(),
            "--block-service-workers".into(),
            "--output-max-size".into(),
            "524288000".into(),
        ];
        if headless {
            args.push("--headless".into());
        }
        if let Some(path) = executable_path
            .map(str::trim)
            .filter(|path| !path.is_empty())
        {
            args.push("--executable-path".into());
            args.push(path.to_string());
        }
        let mut env = std::collections::BTreeMap::new();
        env.insert(
            "PLAYWRIGHT_BROWSERS_PATH".into(),
            self.layout.browsers_dir.to_string_lossy().into_owned(),
        );
        // A user shell may export one of these; they would override the profile
        // isolation above.
        let remove_env = ["PLAYWRIGHT_MCP_HEADLESS", "PLAYWRIGHT_MCP_OUTPUT_DIR"]
            .into_iter()
            .map(str::to_string)
            .collect();
        Ok(McpServerConfig {
            name: crate::capability::BROWSER_SERVER.into(),
            transport: McpTransport::Stdio {
                command: node.to_string_lossy().into_owned(),
                args,
                env,
                remove_env,
                cwd: Some(task_dir.to_path_buf()),
            },
        })
    }
}

/// One task's private Playwright browser.
pub struct TaskBrowser {
    manager: Arc<xgrass_harness::mcp::McpManager>,
    task_id: i64,
    closed: AtomicBool,
    started: AtomicBool,
}

impl TaskBrowser {
    pub fn new(config: McpServerConfig, task_id: i64) -> Arc<Self> {
        let sink: xgrass_harness::mcp::McpEventSink = Arc::new(|_| {});
        let manager = Arc::new(
            xgrass_harness::mcp::McpManager::new(vec![config], sink)
                .with_timeout(Duration::from_secs(60)),
        );
        Arc::new(Self {
            manager,
            task_id,
            closed: AtomicBool::new(false),
            started: AtomicBool::new(false),
        })
    }

    pub fn task_id(&self) -> i64 {
        self.task_id
    }

    pub fn manager(&self) -> &Arc<xgrass_harness::mcp::McpManager> {
        &self.manager
    }

    /// Connect and load the browser tools. A failure does not fail the task:
    /// the caller injects a developer note instead.
    pub async fn preload(&self) -> Result<Vec<String>, String> {
        let result = tokio::time::timeout(
            Duration::from_secs(60),
            self.manager.load_tools(crate::capability::BROWSER_SERVER),
        )
        .await
        .map_err(|_| "browser MCP did not answer within 60s".to_string())?;
        if result.is_ok() {
            self.started.store(true, Ordering::SeqCst);
        }
        result
    }

    /// Best-effort browser close, then terminate the MCP process tree.
    /// Idempotent: `finish_task` and an app-exit sweep may both call it.
    pub async fn close(&self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        if self.started.load(Ordering::SeqCst) {
            let _ = tokio::time::timeout(
                Duration::from_secs(5),
                self.manager.call_tool(
                    crate::capability::BROWSER_SERVER,
                    "browser_close",
                    serde_json::json!({}),
                ),
            )
            .await;
        }
        let _ = tokio::time::timeout(Duration::from_secs(5), self.manager.shutdown()).await;
    }
}

/// Tools the worker browser should never expose: arbitrary-code evaluation and
/// recorder/tracing surfaces that write outside the task's normal output.
pub fn browser_tool_filter() -> xgrass_harness::mcp::McpToolFilter {
    use xgrass_harness::mcp::McpToolFilter;
    McpToolFilter {
        allow: None,
        deny: [
            "browser_run_code_unsafe",
            "browser_generate_locator",
            "browser_annotate",
            "browser_get_config",
            "browser_set_storage_state",
            "browser_storage_state",
            "browser_start_tracing",
            "browser_stop_tracing",
            "browser_start_video",
            "browser_stop_video",
            "browser_video_chapter",
            "browser_video_hide_actions",
            "browser_video_show_actions",
            "browser_start_recording",
            "browser_stop_recording",
        ]
        .into_iter()
        .map(str::to_string)
        .collect(),
        deny_prefixes: Vec::new(),
    }
}

fn command_error(label: &str, output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = stderr
        .lines()
        .chain(stdout.lines())
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("no output");
    format!("{label} failed ({}): {detail}", output.status)
}

/// Turn a browser launch failure into an actionable message. Linux is the only
/// platform where a missing shared library is common; the library name is the
/// useful part.
fn explain_launch_failure(stderr: &[u8], stdout: &[u8]) -> String {
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(stderr),
        String::from_utf8_lossy(stdout)
    );
    if let Some(line) = text
        .lines()
        .find(|line| line.contains("error while loading shared libraries"))
    {
        let library = line
            .split("error while loading shared libraries:")
            .nth(1)
            .and_then(|rest| rest.split(':').next())
            .map(str::trim)
            .unwrap_or("unknown library");
        return format!(
            "Chromium cannot start because the system library {library} is missing. \
             Install it with your distribution's package manager (for Debian/Ubuntu: \
             `sudo apt-get install libnss3 libnspr4 libatk1.0-0 libatk-bridge2.0-0 \
             libcups2 libdrm2 libxkbcommon0 libxcomposite1 libxdamage1 libxfixes3 \
             libxrandr2 libgbm1 libpango-1.0-0 libcairo2 libasound2`), or set a \
             browser executable path in Settings."
        );
    }
    let detail = text
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("Chromium did not start");
    format!("Chromium self-check failed: {detail}")
}

/// Headless is mandatory without a display server on Linux.
pub fn has_display() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::env::var_os("DISPLAY")
            .filter(|value| !value.is_empty())
            .is_some()
            || std::env::var_os("WAYLAND_DISPLAY")
                .filter(|value| !value.is_empty())
                .is_some()
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// Drain a child pipe without blocking the caller's thread forever; used by
/// install diagnostics when a tool writes a lot to stderr.
#[allow(dead_code)]
fn read_pipe(mut pipe: impl Read) -> String {
    let mut text = String::new();
    let _ = pipe.read_to_string(&mut text);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_lives_under_the_runtime_dir() {
        let layout = BrowserLayout::for_data_dir(Path::new("D:/data"));
        assert!(layout.mcp_dir.ends_with("runtime/browser-mcp"));
        assert!(layout.browsers_dir.ends_with("runtime/browsers"));
        assert_eq!(layout.marker(), layout.mcp_dir.join(BROWSER_MCP_MARKER));
    }

    #[test]
    fn missing_shared_library_is_reported_by_name() {
        let message = explain_launch_failure(
            b"node: error while loading shared libraries: libnss3.so: cannot open",
            b"",
        );
        assert!(message.contains("libnss3.so"), "{message}");
        assert!(message.contains("apt-get"), "{message}");
    }

    #[test]
    fn status_starts_not_installed_in_a_fresh_data_dir() {
        let dir = std::env::temp_dir().join(format!("xgrass-browser-{}", uuid::Uuid::new_v4()));
        let runtime = BrowserRuntime::new(&dir);
        let status = runtime.status(None);
        assert_eq!(status.state, "not-installed");
        assert!(!status.ready());
        assert_eq!(status.view()["ready"], false);
    }

    #[test]
    fn live_browser_slots_stop_at_the_cap() {
        let dir = std::env::temp_dir().join(format!("xgrass-browser-{}", uuid::Uuid::new_v4()));
        let runtime = BrowserRuntime::new(&dir);
        assert!(runtime.try_reserve_slot());
        assert!(runtime.try_reserve_slot());
        assert!(!runtime.try_reserve_slot());
        assert_eq!(runtime.active_tasks(), MAX_LIVE_BROWSERS);
        runtime.release_slot();
        assert!(runtime.try_reserve_slot());
        runtime.release_slot();
        runtime.release_slot();
        assert_eq!(runtime.active_tasks(), 0);
    }

    #[test]
    fn browser_filter_hides_unsafe_code_and_recording() {
        let filter = browser_tool_filter();
        assert!(filter.permits("browser_navigate"));
        assert!(filter.permits("browser_take_screenshot"));
        assert!(!filter.permits("browser_run_code_unsafe"));
        assert!(!filter.permits("browser_start_video"));
        assert!(!filter.permits("browser_storage_state"));
    }

    #[tokio::test]
    async fn two_task_browsers_get_distinct_processes() {
        if std::process::Command::new("node")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let dir = std::env::temp_dir().join(format!("xgrass-browser-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let server = dir.join("pid-mcp.js");
        std::fs::write(
            &server,
            r#"
const fs = require('fs');
const readline = require('readline');
fs.writeFileSync(process.argv[2], String(process.pid));
const rl = readline.createInterface({ input: process.stdin });
const send = (value) => process.stdout.write(JSON.stringify(value) + '\n');
rl.on('line', (line) => {
  let request;
  try { request = JSON.parse(line); } catch { return; }
  const id = request.id;
  if (request.method === 'initialize') {
    send({ jsonrpc: '2.0', id, result: {
      protocolVersion: '2025-06-18', capabilities: { tools: {} },
      serverInfo: { name: 'fake', version: '1.0.0' }
    }});
  } else if (request.method === 'tools/list') {
    send({ jsonrpc: '2.0', id, result: { tools: [{
      name: 'browser_close', description: 'Close', inputSchema: { type: 'object', properties: {} }
    }]}});
  } else if (request.method === 'tools/call') {
    send({ jsonrpc: '2.0', id, result: { content: [{ type: 'text', text: 'closed' }] } });
  } else if (id !== undefined) {
    send({ jsonrpc: '2.0', id, result: {} });
  }
});
"#,
        )
        .unwrap();
        let config = |pid_file: &std::path::Path| McpServerConfig {
            name: "playwright".into(),
            transport: McpTransport::Stdio {
                command: "node".into(),
                args: vec![
                    server.to_string_lossy().into_owned(),
                    pid_file.to_string_lossy().into_owned(),
                ],
                env: Default::default(),
                remove_env: Default::default(),
                cwd: Some(dir.clone()),
            },
        };
        let one_pid = dir.join("one.pid");
        let two_pid = dir.join("two.pid");
        let one = TaskBrowser::new(config(&one_pid), 1);
        let two = TaskBrowser::new(config(&two_pid), 2);
        one.preload().await.unwrap();
        two.preload().await.unwrap();
        let first_pid = std::fs::read_to_string(&one_pid).unwrap();
        let second_pid = std::fs::read_to_string(&two_pid).unwrap();
        assert_ne!(first_pid, second_pid);
        one.close().await;
        two.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn playwright_config_is_isolated_and_task_scoped() {
        let dir = std::env::temp_dir().join(format!("xgrass-browser-{}", uuid::Uuid::new_v4()));
        let runtime = BrowserRuntime::new(&dir);
        std::fs::create_dir_all(
            runtime
                .layout()
                .mcp_dir
                .join("node_modules/@playwright/mcp"),
        )
        .unwrap();
        std::fs::write(runtime.layout().cli_js(), "// cli").unwrap();
        let node_dir = runtime.layout().runtime_root.join("node");
        std::fs::create_dir_all(&node_dir).unwrap();
        let node_name = if cfg!(windows) { "node.exe" } else { "node" };
        std::fs::write(node_dir.join(node_name), "// node").unwrap();
        let task = dir.join("tasks/1");
        let config = runtime.playwright_config(&task, true, None).unwrap();
        assert_eq!(config.name, "playwright");
        match config.transport {
            McpTransport::Stdio {
                args,
                env,
                remove_env,
                cwd,
                ..
            } => {
                assert!(args.contains(&"--isolated".to_string()));
                assert!(args.contains(&"--headless".to_string()));
                assert!(args.windows(2).any(|pair| pair[0] == "--output-dir"
                    && pair[1].contains("tasks")
                    && pair[1].contains("browser")));
                assert!(env.contains_key("PLAYWRIGHT_BROWSERS_PATH"));
                assert!(remove_env.contains("PLAYWRIGHT_MCP_HEADLESS"));
                assert_eq!(cwd.as_deref(), Some(task.as_path()));
            }
            _ => panic!("expected stdio transport"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
