//! Per-task Playwright browser: install, readiness and MCP launch config.
//!
//! The browser is a worker-only capability. `@playwright/mcp` is pinned and
//! installed with the app's own Node under `data_dir/runtime/browser-mcp`;
//! Chromium lives under `data_dir/runtime/browsers`. Every task gets its own
//! `McpManager` (see `subagent_backend`) and its own working copy of the app's
//! browser profile under `data_dir/runtime/browser-profile-live/{taskId}`.
//!
//! The seed profile (`data_dir/runtime/browser-profile`) is never opened by
//! Chromium: each task copies it at start, and every persistent task writes its
//! copy back (replacing the seed whole) when the browser has closed. Writes are
//! serialized by [`BrowserRuntime::commit_lock`]; the last close wins.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::{broadcast, oneshot};
use tracing::{info, warn};
use xgrass_harness::mcp::{McpServerConfig, McpTransport};
use xgrass_harness::tool::{ToolCallRequest, ToolContext, ToolGate, ToolOutcome};

use crate::chat::{ApprovalDecision, ApprovalRegistry};
use crate::db::Db;
use crate::events::ChatEvent;
use crate::runtime::{ensure_node_runtime, find_named_file, RuntimeLayout};
use crate::settings::Settings;

const BROWSER_CONSENT_TIMEOUT: Duration = Duration::from_secs(120);

/// Pinned Playwright MCP release.
///
/// Upgrade procedure:
/// 1. `npm view @playwright/mcp version` and read its README `--help`.
/// 2. Re-check the flags used in [`playwright_config`] (especially
///    `--isolated`, `--user-data-dir`, `--headless`, `--output-dir`,
///    `--executable-path`). `--isolated` and `--user-data-dir` stay mutually
///    exclusive.
/// 3. Bump the constant and `BROWSER_MCP_MARKER`; the marker forces a reinstall
///    on the next start because Chromium is pinned with the package.
/// 4. Run `cargo test -p xgrass-core browser` and one real browser task on all
///    three platforms.
pub const PLAYWRIGHT_MCP_VERSION: &str = "0.0.87";

const BROWSER_MCP_MARKER: &str = ".browser-mcp-ready";
const BROWSER_DIR_NAME: &str = "browser-mcp";
const BROWSERS_DIR_NAME: &str = "browsers";
const BROWSER_PROFILE_DIR_NAME: &str = "browser-profile";
const BROWSER_PROFILE_LIVE_DIR_NAME: &str = "browser-profile-live";
const BROWSER_PROFILE_TMP_DIR_NAME: &str = "browser-profile.tmp";
const BROWSER_PROFILE_OLD_DIR_NAME: &str = "browser-profile.old";
/// Maximum live per-task browsers. Each Chromium costs hundreds of MB.
pub const MAX_LIVE_BROWSERS: usize = 2;

/// Directory names Chromium fills with disposable caches or crash data. They
/// are skipped on every copy, on all platforms, because cookies and logins
/// live elsewhere (`Network`, `Local Storage`, `IndexedDB`, `Login Data`).
const PROFILE_EXCLUDED_DIRS: [&str; 7] = [
    "Cache",
    "Code Cache",
    "GPUCache",
    "GrShaderCache",
    "ShaderCache",
    "Crashpad",
    "BrowserMetrics",
];

/// Chromium singleton files that belong to a running browser process. The
/// seed is never opened by Chromium, so these should not exist there; if a
/// copy finds stale ones they are skipped.
const PROFILE_LOCK_FILES: [&str; 3] = ["SingletonLock", "SingletonCookie", "SingletonSocket"];

/// Everything the browser needs under `data_dir/runtime`.
#[derive(Clone, Debug)]
pub struct BrowserLayout {
    pub runtime_root: PathBuf,
    pub mcp_dir: PathBuf,
    pub browsers_dir: PathBuf,
    /// Persistent seed profile. Chromium never opens this directory directly.
    pub profile_dir: PathBuf,
    /// Parent of the per-task working copies (`browser-profile-live/{taskId}`).
    pub profile_live_root: PathBuf,
}

impl BrowserLayout {
    pub fn for_data_dir(data_dir: &Path) -> Self {
        let runtime_root = RuntimeLayout::for_data_dir(data_dir).root;
        Self {
            mcp_dir: runtime_root.join(BROWSER_DIR_NAME),
            browsers_dir: runtime_root.join(BROWSERS_DIR_NAME),
            profile_dir: runtime_root.join(BROWSER_PROFILE_DIR_NAME),
            profile_live_root: runtime_root.join(BROWSER_PROFILE_LIVE_DIR_NAME),
            runtime_root,
        }
    }

    fn marker(&self) -> PathBuf {
        self.mcp_dir.join(BROWSER_MCP_MARKER)
    }

    fn cli_js(&self) -> PathBuf {
        self.mcp_dir.join("node_modules/@playwright/mcp/cli.js")
    }

    pub fn live_profile_dir(&self, task_id: i64) -> PathBuf {
        self.profile_live_root.join(task_id.to_string())
    }

    fn profile_tmp_dir(&self) -> PathBuf {
        self.runtime_root.join(BROWSER_PROFILE_TMP_DIR_NAME)
    }

    fn profile_old_dir(&self) -> PathBuf {
        self.runtime_root.join(BROWSER_PROFILE_OLD_DIR_NAME)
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
    /// Serializes profile write-backs so two closing browsers never copy into
    /// the seed at the same time.
    commit_lock: Mutex<()>,
    approvals: ApprovalRegistry,
    events: broadcast::Sender<ChatEvent>,
    /// `task_id -> request_id` for origin consent prompts still waiting.
    pending: Arc<Mutex<HashMap<i64, String>>>,
}

impl BrowserRuntime {
    pub fn new(
        data_dir: &Path,
        approvals: ApprovalRegistry,
        events: broadcast::Sender<ChatEvent>,
    ) -> Self {
        let runtime = Self {
            data_dir: data_dir.to_path_buf(),
            layout: BrowserLayout::for_data_dir(data_dir),
            state: Mutex::new(InstallState::Idle),
            installing: AtomicBool::new(false),
            active_tasks: std::sync::atomic::AtomicUsize::new(0),
            commit_lock: Mutex::new(()),
            approvals,
            events,
            pending: Arc::new(Mutex::new(HashMap::new())),
        };
        runtime.cleanup_stale_live();
        runtime
    }

    /// Shared pending-consent map handed to [`BrowserConsentGate`].
    pub(crate) fn pending_requests(&self) -> Arc<Mutex<HashMap<i64, String>>> {
        self.pending.clone()
    }

    /// Fail this task's pending browser consent immediately, mirroring CUA.
    pub fn fail_pending_for(&self, task_id: i64) {
        let request_id = self
            .pending
            .lock()
            .expect("browser pending lock")
            .remove(&task_id);
        let Some(request_id) = request_id else {
            return;
        };
        if let Some(sender) = self
            .approvals
            .lock()
            .expect("approvals lock")
            .remove(&request_id)
        {
            let _ = sender.send(ApprovalDecision::Deny);
        }
        let _ = self.events.send(ChatEvent::ApprovalDismiss { request_id });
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

    /// On startup no browser can be live yet, so any per-task copy left in
    /// `browser-profile-live` is a crash leftover and is removed. Stale seed
    /// lock files are cleared for the same reason.
    pub fn cleanup_stale_live(&self) {
        if self.active_tasks() != 0 {
            return;
        }
        if let Ok(entries) = std::fs::read_dir(&self.layout.profile_live_root) {
            for entry in entries.flatten() {
                let path = entry.path();
                let result = if path.is_dir() {
                    remove_dir_all_retry(&path)
                } else {
                    std::fs::remove_file(&path)
                };
                match result {
                    Ok(()) => info!(path = %path.display(), "removed stale browser profile copy"),
                    Err(error) => warn!(
                        path = %path.display(),
                        "could not remove stale browser profile copy: {error}"
                    ),
                }
            }
        }
        let tmp = self.layout.profile_tmp_dir();
        if tmp.exists() {
            if let Err(error) = remove_dir_all_retry(&tmp) {
                warn!(
                    path = %tmp.display(),
                    "could not remove stale browser profile staging copy: {error}"
                );
            }
        }
        let old = self.layout.profile_old_dir();
        if old.exists() {
            if !self.layout.profile_dir.exists() {
                match std::fs::rename(&old, &self.layout.profile_dir) {
                    Ok(()) => info!("restored browser profile seed from interrupted write-back"),
                    Err(error) => warn!("could not restore browser profile seed: {error}"),
                }
            } else if let Err(error) = remove_dir_all_retry(&old) {
                warn!(
                    path = %old.display(),
                    "could not remove stale browser profile backup: {error}"
                );
            }
        }
        self.remove_seed_locks();
    }

    fn remove_seed_locks(&self) {
        for name in PROFILE_LOCK_FILES {
            let path = self.layout.profile_dir.join(name);
            if path.symlink_metadata().is_ok() {
                match std::fs::remove_file(&path) {
                    Ok(()) => info!(path = %path.display(), "removed stale browser profile lock"),
                    Err(error) => warn!(
                        path = %path.display(),
                        "could not remove stale browser profile lock: {error}"
                    ),
                }
            }
        }
    }

    /// Copy the seed profile into a fresh per-task working copy. The seed is
    /// created empty when it does not exist yet. Disposable caches are skipped.
    /// Serialized with write-backs so a copy never observes a half-swapped seed.
    pub fn clone_seed_to(&self, live_dir: &Path) -> Result<(), String> {
        let _guard = self
            .commit_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        std::fs::create_dir_all(&self.layout.profile_dir).map_err(|error| {
            format!(
                "create browser seed profile {}: {error}",
                self.layout.profile_dir.display()
            )
        })?;
        self.remove_seed_locks();
        if let Some(parent) = live_dir.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("create {}: {error}", parent.display()))?;
        }
        if live_dir.exists() {
            remove_dir_all_retry(live_dir)
                .map_err(|error| format!("clear {}: {error}", live_dir.display()))?;
        }
        match copy_profile_tree(&self.layout.profile_dir, live_dir) {
            Ok(()) => {
                info!(
                    live = %live_dir.display(),
                    "copied browser profile seed to task copy"
                );
                Ok(())
            }
            Err(error) => {
                let _ = remove_dir_all_retry(live_dir);
                warn!(
                    live = %live_dir.display(),
                    "browser profile copy failed: {error}"
                );
                Err(error)
            }
        }
    }

    /// Replace the seed with this task copy, under the process-wide commit
    /// lock. The new copy is staged in `browser-profile.tmp` first; if any step
    /// fails the old seed is kept. The task copy is removed on success.
    pub fn commit_live_to_seed(&self, live_dir: &Path) -> Result<(), String> {
        let _guard = self
            .commit_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !live_dir.is_dir() {
            let error = format!("browser profile copy {} is missing", live_dir.display());
            warn!("browser profile write-back failed: {error}");
            return Err(error);
        }
        let seed = &self.layout.profile_dir;
        let tmp = self.layout.profile_tmp_dir();
        let old = self.layout.profile_old_dir();
        if tmp.exists() {
            remove_dir_all_retry(&tmp)
                .map_err(|error| format!("clear {}: {error}", tmp.display()))?;
        }
        if let Err(error) = copy_profile_tree(live_dir, &tmp) {
            let _ = remove_dir_all_retry(&tmp);
            warn!("browser profile write-back failed: {error}");
            return Err(error);
        }
        if let Some(parent) = seed.parent() {
            if let Err(error) = std::fs::create_dir_all(parent) {
                let _ = remove_dir_all_retry(&tmp);
                let error = format!("create {}: {error}", parent.display());
                warn!("browser profile write-back failed: {error}");
                return Err(error);
            }
        }
        if old.exists() {
            if let Err(error) = remove_dir_all_retry(&old) {
                let _ = remove_dir_all_retry(&tmp);
                let error = format!("clear {}: {error}", old.display());
                warn!("browser profile write-back failed: {error}");
                return Err(error);
            }
        }
        let had_seed = seed.exists();
        if had_seed {
            if let Err(error) = std::fs::rename(seed, &old) {
                let _ = remove_dir_all_retry(&tmp);
                let error = format!("stage old browser profile: {error}");
                warn!("browser profile write-back failed: {error}");
                return Err(error);
            }
        }
        if let Err(error) = std::fs::rename(&tmp, seed) {
            if had_seed {
                let _ = std::fs::rename(&old, seed);
            }
            let _ = remove_dir_all_retry(&tmp);
            let error = format!("replace browser profile seed: {error}");
            warn!("browser profile write-back failed: {error}");
            return Err(error);
        }
        if had_seed {
            if let Err(error) = remove_dir_all_retry(&old) {
                warn!(
                    path = %old.display(),
                    "could not remove old browser profile backup: {error}"
                );
            }
        }
        info!("browser profile write-back succeeded");
        if let Err(error) = self.remove_live(live_dir) {
            warn!("browser profile copy cleanup after write-back failed: {error}");
        }
        Ok(())
    }

    /// Remove one task's working copy. Missing copies are treated as already
    /// removed.
    pub fn remove_live(&self, live_dir: &Path) -> Result<(), String> {
        if !live_dir.exists() {
            return Ok(());
        }
        match remove_dir_all_retry(live_dir) {
            Ok(()) => {
                info!(live = %live_dir.display(), "removed browser profile task copy");
                Ok(())
            }
            Err(error) => {
                warn!(
                    live = %live_dir.display(),
                    "could not remove browser profile task copy: {error}"
                );
                Err(format!("remove {}: {error}", live_dir.display()))
            }
        }
    }

    /// Forget every saved login. Refused while any live browser holds a slot.
    pub fn clear_profile(&self) -> Result<(), String> {
        if self.active_tasks() != 0 {
            return Err("代理浏览器正在使用中，无法清除登录资料；请等待任务结束后重试".to_string());
        }
        let _guard = self
            .commit_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut first_error = None;
        for dir in [
            self.layout.profile_dir.clone(),
            self.layout.profile_tmp_dir(),
            self.layout.profile_old_dir(),
            self.layout.profile_live_root.clone(),
        ] {
            if dir.exists() {
                if let Err(error) = remove_dir_all_retry(&dir) {
                    let message = format!("remove {}: {error}", dir.display());
                    warn!("browser profile clear failed: {message}");
                    first_error.get_or_insert(message);
                }
            }
        }
        self.remove_seed_locks();
        match first_error {
            Some(error) => Err(error),
            None => {
                info!("cleared browser profile");
                Ok(())
            }
        }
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

        let mut command = Command::new(&node);
        command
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
            .stdin(Stdio::null());
        hide_windows_console(&mut command);
        let output = command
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
            let mut command = Command::new(&node);
            command
                .arg(&playwright_cli)
                .args(["install", "chromium"])
                .env("PLAYWRIGHT_BROWSERS_PATH", &self.layout.browsers_dir)
                .stdin(Stdio::null());
            hide_windows_console(&mut command);
            let output = command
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
        hide_windows_console(&mut command);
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
    /// output directory is `tasks/{id}/browser`. With `user_data_dir` the
    /// browser opens that persistent working copy; without it the browser runs
    /// isolated in memory.
    pub fn playwright_config(
        &self,
        task_dir: &Path,
        user_data_dir: Option<&Path>,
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
            "--output-dir".into(),
            output_dir.to_string_lossy().into_owned(),
            "--block-service-workers".into(),
            "--output-max-size".into(),
            "524288000".into(),
        ];
        match user_data_dir {
            Some(dir) => {
                args.push("--user-data-dir".into());
                args.push(dir.to_string_lossy().into_owned());
            }
            None => args.push("--isolated".into()),
        }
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
        // selection above.
        let remove_env = [
            "PLAYWRIGHT_MCP_HEADLESS",
            "PLAYWRIGHT_MCP_OUTPUT_DIR",
            "PLAYWRIGHT_MCP_ISOLATED",
            "PLAYWRIGHT_MCP_USER_DATA_DIR",
            "PLAYWRIGHT_MCP_STORAGE_STATE",
            "PLAYWRIGHT_MCP_CAPS",
        ]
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
    /// True when this browser owns a persistent working copy to write back.
    persist: bool,
    /// `browser-profile-live/{taskId}` for persistent and fallback copies.
    live_dir: Option<PathBuf>,
    /// Present for browsers opened through `open_task_browser`; owns the slot
    /// release and the profile write-back / cleanup.
    runtime: Option<Arc<BrowserRuntime>>,
}

impl TaskBrowser {
    pub fn new(config: McpServerConfig, task_id: i64) -> Arc<Self> {
        Self::build(config, task_id, false, None, None)
    }

    pub fn new_managed(
        config: McpServerConfig,
        task_id: i64,
        persist: bool,
        live_dir: Option<PathBuf>,
        runtime: Arc<BrowserRuntime>,
    ) -> Arc<Self> {
        Self::build(config, task_id, persist, live_dir, Some(runtime))
    }

    fn build(
        config: McpServerConfig,
        task_id: i64,
        persist: bool,
        live_dir: Option<PathBuf>,
        runtime: Option<Arc<BrowserRuntime>>,
    ) -> Arc<Self> {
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
            persist,
            live_dir,
            runtime,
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

    /// Best-effort browser close, terminate the MCP process tree, then write
    /// the persistent profile copy back to the seed and delete the copy.
    /// Finally release the live-browser slot. Idempotent: `finish_task` and an
    /// app-exit sweep may both call it.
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
        if let Some(live_dir) = self.live_dir.clone() {
            if let Some(runtime) = self.runtime.clone() {
                let persist = self.persist;
                let result = tokio::task::spawn_blocking(move || {
                    if persist {
                        if let Err(error) = runtime.commit_live_to_seed(&live_dir) {
                            warn!("browser profile write-back failed: {error}");
                        }
                    }
                    if let Err(error) = runtime.remove_live(&live_dir) {
                        warn!("browser profile copy cleanup failed: {error}");
                    }
                })
                .await;
                if let Err(error) = result {
                    warn!("browser profile close task failed: {error}");
                }
            }
        }
        if let Some(runtime) = &self.runtime {
            runtime.release_slot();
        }
    }
}

/// Parse `scheme://host[:port]` from a browser URL. Non-http(s) URLs and
/// opaque origins return `None` so the gate falls back to the last origin.
pub fn browser_origin(url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(url.trim()).ok()?;
    let scheme = parsed.scheme();
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?;
    if host.is_empty() {
        return None;
    }
    Some(match parsed.port() {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    })
}

fn raw_browser_tool(name: &str) -> Option<&str> {
    name.strip_prefix("mcp__playwright__")
}

/// Per-task browser consent gate: asks by origin when the global policy is
/// `ask`, remembers the task's last navigated origin and persists "Always allow"
/// origins with the rest of settings.
pub struct BrowserConsentGate {
    settings: Arc<RwLock<Settings>>,
    db: Db,
    events: broadcast::Sender<ChatEvent>,
    approvals: ApprovalRegistry,
    pending: Arc<Mutex<HashMap<i64, String>>>,
    task_id: i64,
    task_name: String,
    last_origin: Mutex<Option<String>>,
    /// `origin -> allowed` for this task.
    session: Mutex<HashMap<String, bool>>,
}

impl BrowserConsentGate {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        settings: Arc<RwLock<Settings>>,
        db: Db,
        events: broadcast::Sender<ChatEvent>,
        approvals: ApprovalRegistry,
        pending: Arc<Mutex<HashMap<i64, String>>>,
        task_id: i64,
        task_name: String,
    ) -> Self {
        Self {
            settings,
            db,
            events,
            approvals,
            pending,
            task_id,
            task_name,
            last_origin: Mutex::new(None),
            session: Mutex::new(HashMap::new()),
        }
    }

    fn clear_pending(&self, request_id: &str) {
        let mut pending = self.pending.lock().expect("browser pending lock");
        if pending
            .get(&self.task_id)
            .is_some_and(|current| current == request_id)
        {
            pending.remove(&self.task_id);
        }
    }

    fn identity(&self, arguments: &Value) -> String {
        arguments
            .get("url")
            .and_then(Value::as_str)
            .and_then(browser_origin)
            .or_else(|| {
                self.last_origin
                    .lock()
                    .expect("browser origin lock")
                    .clone()
            })
            .unwrap_or_else(|| "browser".into())
    }

    fn decision_allowed(&self, identity: &str) -> Option<bool> {
        self.session
            .lock()
            .expect("browser consent lock")
            .get(identity)
            .copied()
    }

    fn remember(&self, identity: &str, allowed: bool) {
        self.session
            .lock()
            .expect("browser consent lock")
            .insert(identity.to_string(), allowed);
    }

    fn persist_origin(&self, origin: &str) {
        let mut settings = self.settings.write().expect("settings lock");
        if !settings
            .browser_always_allow_origins
            .iter()
            .any(|value| value == origin)
        {
            settings
                .browser_always_allow_origins
                .push(origin.to_string());
            settings.browser_always_allow_origins.sort();
        }
        if let Err(error) = Settings::save(&self.db, &settings) {
            warn!("browser: save always-allow origins failed: {error}");
        }
    }

    async fn ask_user(&self, origin: &str) -> ApprovalDecision {
        let request_id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = oneshot::channel();
        self.approvals
            .lock()
            .expect("approvals lock")
            .insert(request_id.clone(), tx);
        self.pending
            .lock()
            .expect("browser pending lock")
            .insert(self.task_id, request_id.clone());
        let _ = self.events.send(ChatEvent::ApprovalAsk {
            request_id: request_id.clone(),
            tool_name: "浏览器".into(),
            permissions: origin.to_string(),
            justification: format!("任务「{}」请求访问 {origin}。", self.task_name),
            command: None,
            rememberable: true,
        });
        let result = tokio::time::timeout(BROWSER_CONSENT_TIMEOUT, rx).await;
        self.clear_pending(&request_id);
        match result {
            Ok(Ok(decision)) => decision,
            _ => {
                self.approvals
                    .lock()
                    .expect("approvals lock")
                    .remove(&request_id);
                ApprovalDecision::Deny
            }
        }
    }
}

#[async_trait]
impl ToolGate for BrowserConsentGate {
    async fn before(
        &self,
        _ctx: &ToolContext,
        call: &ToolCallRequest,
        arguments: &mut Value,
    ) -> Result<(), ToolOutcome> {
        let Some(tool) = raw_browser_tool(&call.name) else {
            return Ok(());
        };
        if tool == "load_tools" {
            return Ok(());
        }
        let identity = self.identity(arguments);
        let (policy_always, persisted) = {
            let settings = self.settings.read().expect("settings lock");
            (
                settings.browser_auto_approve_name() == "always",
                settings
                    .browser_always_allow_origins
                    .iter()
                    .any(|origin| origin == &identity),
            )
        };
        if policy_always || persisted {
            return Ok(());
        }
        match self.decision_allowed(&identity) {
            Some(true) => return Ok(()),
            Some(false) => {
                return Err(ToolOutcome::failure(
                    &call.name,
                    "USER_DENIED",
                    format!(
                        "The user declined browser access to {identity} for this task. Do not ask again; stop and report that this step needs approval."
                    ),
                ))
            }
            None => {}
        }
        let decision = self.ask_user(&identity).await;
        match decision {
            ApprovalDecision::Deny => {
                self.remember(&identity, false);
                Err(ToolOutcome::failure(
                    &call.name,
                    "USER_DENIED",
                    format!("The user declined browser access to {identity}. Do not retry; report the blocked step."),
                ))
            }
            ApprovalDecision::Allow => {
                self.remember(&identity, true);
                Ok(())
            }
            ApprovalDecision::Always => {
                self.remember(&identity, true);
                self.persist_origin(&identity);
                Ok(())
            }
        }
    }

    async fn after(
        &self,
        _ctx: &ToolContext,
        call: &ToolCallRequest,
        outcome: ToolOutcome,
    ) -> ToolOutcome {
        if raw_browser_tool(&call.name).is_some() && !outcome.is_error {
            if let Ok(value) = serde_json::from_str::<Value>(&call.arguments) {
                if let Some(origin) = value
                    .get("url")
                    .and_then(Value::as_str)
                    .and_then(browser_origin)
                {
                    *self.last_origin.lock().expect("browser origin lock") = Some(origin);
                }
            }
        }
        outcome
    }
}

/// Keep console-subsystem helpers (`node.exe`, `tar.exe`, ...) from opening a
/// visible Windows Terminal window when launched from the GUI app.
#[cfg(windows)]
fn hide_windows_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}

#[cfg(not(windows))]
fn hide_windows_console(_command: &mut Command) {}

fn remove_dir_all_retry(path: &Path) -> std::io::Result<()> {
    let mut last = None;
    for attempt in 0..5 {
        match std::fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                last = Some(error);
                if attempt < 4 {
                    std::thread::sleep(Duration::from_millis(80));
                }
            }
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("remove directory failed")))
}

fn is_excluded_profile_dir(relative: &Path) -> bool {
    let name = relative
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or_default();
    if PROFILE_EXCLUDED_DIRS
        .iter()
        .any(|excluded| name.eq_ignore_ascii_case(excluded))
    {
        return true;
    }
    if name.eq_ignore_ascii_case("CacheStorage") {
        let parent = relative
            .parent()
            .and_then(Path::file_name)
            .and_then(OsStr::to_str)
            .unwrap_or_default();
        if parent.eq_ignore_ascii_case("Service Worker") {
            return true;
        }
    }
    false
}

fn is_profile_lock_file(relative: &Path) -> bool {
    let Some(name) = relative.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    PROFILE_LOCK_FILES
        .iter()
        .any(|lock| name.eq_ignore_ascii_case(lock))
}

fn copy_profile_tree(src: &Path, dst: &Path) -> Result<(), String> {
    copy_profile_dir(src, dst, Path::new(""))
}

fn copy_profile_dir(src: &Path, dst: &Path, relative: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|error| format!("create {}: {error}", dst.display()))?;
    let entries = match std::fs::read_dir(src) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("read {}: {error}", src.display())),
    };
    for entry in entries {
        let entry = entry.map_err(|error| format!("read {}: {error}", src.display()))?;
        let name = entry.file_name();
        let child_relative = relative.join(&name);
        let file_type = entry
            .file_type()
            .map_err(|error| format!("stat {}: {error}", entry.path().display()))?;
        // Symlinks and special files (Chromium singleton sockets on Unix) are
        // never part of a copied login profile.
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if is_excluded_profile_dir(&child_relative) {
                continue;
            }
            copy_profile_dir(&entry.path(), &dst.join(&name), &child_relative)?;
        } else if file_type.is_file() {
            if is_profile_lock_file(&child_relative) {
                continue;
            }
            let target = dst.join(&name);
            std::fs::copy(entry.path(), &target).map_err(|error| {
                format!(
                    "copy {} to {}: {error}",
                    entry.path().display(),
                    target.display()
                )
            })?;
        }
    }
    Ok(())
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
        deny_prefixes: [
            "browser_cookie_",
            "browser_localstorage_",
            "browser_sessionstorage_",
        ]
        .into_iter()
        .map(str::to_string)
        .collect(),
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

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("xgrass-browser-{}", uuid::Uuid::new_v4()))
    }

    fn test_runtime(data_dir: &Path) -> BrowserRuntime {
        BrowserRuntime::new(
            data_dir,
            Arc::new(Mutex::new(HashMap::new())),
            broadcast::channel(8).0,
        )
    }

    fn pending_map() -> Arc<Mutex<HashMap<i64, String>>> {
        Arc::new(Mutex::new(HashMap::new()))
    }

    fn install_fake_components(runtime: &BrowserRuntime) {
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
    }

    fn dummy_mcp_config() -> McpServerConfig {
        McpServerConfig {
            name: "playwright".into(),
            transport: McpTransport::Stdio {
                command: "node".into(),
                args: vec![],
                env: Default::default(),
                remove_env: Default::default(),
                cwd: None,
            },
        }
    }

    fn write_file(path: &Path, body: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    #[test]
    fn layout_lives_under_the_runtime_dir() {
        let layout = BrowserLayout::for_data_dir(Path::new("D:/data"));
        assert!(layout.mcp_dir.ends_with("runtime/browser-mcp"));
        assert!(layout.browsers_dir.ends_with("runtime/browsers"));
        assert!(layout.profile_dir.ends_with("runtime/browser-profile"));
        assert!(layout
            .profile_live_root
            .ends_with("runtime/browser-profile-live"));
        assert_eq!(layout.marker(), layout.mcp_dir.join(BROWSER_MCP_MARKER));
        assert_eq!(
            layout.live_profile_dir(42),
            layout.profile_live_root.join("42")
        );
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
        let runtime = test_runtime(&dir);
        let status = runtime.status(None);
        assert_eq!(status.state, "not-installed");
        assert!(!status.ready());
        assert_eq!(status.view()["ready"], false);
    }

    #[test]
    fn live_browser_slots_stop_at_the_cap() {
        let dir = std::env::temp_dir().join(format!("xgrass-browser-{}", uuid::Uuid::new_v4()));
        let runtime = test_runtime(&dir);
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
        assert!(!filter.permits("browser_set_storage_state"));
        assert!(!filter.permits("browser_cookie_get"));
        assert!(!filter.permits("browser_cookie_list"));
        assert!(!filter.permits("browser_cookie_set"));
        assert!(!filter.permits("browser_localstorage_list"));
        assert!(!filter.permits("browser_sessionstorage_get"));
        assert!(filter.permits("browser_tabs"));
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
        let dir = temp_dir();
        let runtime = test_runtime(&dir);
        install_fake_components(&runtime);
        let task = dir.join("tasks/1");
        let config = runtime.playwright_config(&task, None, true, None).unwrap();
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
                assert!(!args.contains(&"--user-data-dir".to_string()));
                assert!(args.contains(&"--headless".to_string()));
                assert!(args.windows(2).any(|pair| pair[0] == "--output-dir"
                    && pair[1].contains("tasks")
                    && pair[1].contains("browser")));
                assert!(env.contains_key("PLAYWRIGHT_BROWSERS_PATH"));
                for name in [
                    "PLAYWRIGHT_MCP_HEADLESS",
                    "PLAYWRIGHT_MCP_OUTPUT_DIR",
                    "PLAYWRIGHT_MCP_ISOLATED",
                    "PLAYWRIGHT_MCP_USER_DATA_DIR",
                    "PLAYWRIGHT_MCP_STORAGE_STATE",
                    "PLAYWRIGHT_MCP_CAPS",
                ] {
                    assert!(remove_env.contains(name), "missing remove_env {name}");
                }
                assert_eq!(cwd.as_deref(), Some(task.as_path()));
            }
            _ => panic!("expected stdio transport"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn playwright_config_uses_the_live_profile_directory() {
        let dir = temp_dir();
        let runtime = test_runtime(&dir);
        install_fake_components(&runtime);
        let task = dir.join("tasks/7");
        let live = runtime.layout().live_profile_dir(7);
        let config = runtime
            .playwright_config(&task, Some(&live), true, None)
            .unwrap();
        match config.transport {
            McpTransport::Stdio { args, .. } => {
                assert!(!args.contains(&"--isolated".to_string()));
                assert!(args.windows(2).any(|pair| {
                    pair[0] == "--user-data-dir"
                        && Path::new(&pair[1]).ends_with("browser-profile-live/7")
                }));
                assert!(args.windows(2).any(|pair| {
                    pair[0] == "--output-dir"
                        && pair[1].contains("tasks")
                        && pair[1].contains("browser")
                }));
            }
            _ => panic!("expected stdio transport"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cloning_the_seed_copies_logins_and_skips_caches() {
        let dir = temp_dir();
        let runtime = test_runtime(&dir);
        let seed = runtime.layout().profile_dir.clone();
        for kept in [
            "Default/Network/Cookies",
            "Default/Login Data",
            "Default/Local Storage/leveldb/000003.log",
            "Default/IndexedDB/https_example_0.indexeddb.leveldb/000003.log",
            "Default/Preferences",
            "Default/Network/TransportSecurity",
        ] {
            write_file(&seed.join(kept), "kept");
        }
        for excluded in [
            "Default/Cache/cache-sentinel",
            "Default/Code Cache/code-sentinel",
            "Default/GPUCache/gpu-sentinel",
            "GrShaderCache/shader-sentinel",
            "ShaderCache/shader-sentinel",
            "Default/Service Worker/CacheStorage/sw-sentinel",
            "Crashpad/report-sentinel",
            "BrowserMetrics/metrics-sentinel",
        ] {
            write_file(&seed.join(excluded), "excluded");
        }
        write_file(&seed.join("SingletonLock"), "stale");
        let live = runtime.layout().live_profile_dir(3);
        runtime.clone_seed_to(&live).unwrap();

        assert!(live.join("Default/Network/Cookies").is_file());
        assert!(live.join("Default/Login Data").is_file());
        assert!(live
            .join("Default/Local Storage/leveldb/000003.log")
            .is_file());
        assert!(live.join("Default/Preferences").is_file());
        assert!(live.join("Default/Network/TransportSecurity").is_file());
        for excluded in [
            "Default/Cache/cache-sentinel",
            "Default/Code Cache/code-sentinel",
            "Default/GPUCache/gpu-sentinel",
            "GrShaderCache/shader-sentinel",
            "ShaderCache/shader-sentinel",
            "Default/Service Worker/CacheStorage/sw-sentinel",
            "Crashpad/report-sentinel",
            "BrowserMetrics/metrics-sentinel",
            "SingletonLock",
        ] {
            assert!(
                !live.join(excluded).exists(),
                "{excluded} should be skipped"
            );
        }
        // The stale lock on the seed itself is cleared as well.
        assert!(!seed.join("SingletonLock").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cloning_without_a_seed_creates_an_empty_profile_copy() {
        let dir = temp_dir();
        let runtime = test_runtime(&dir);
        let live = runtime.layout().live_profile_dir(1);
        runtime.clone_seed_to(&live).unwrap();
        assert!(runtime.layout().profile_dir.is_dir());
        assert!(live.is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn both_persistent_browsers_write_back_and_the_later_close_overwrites() {
        let dir = temp_dir();
        let runtime = Arc::new(test_runtime(&dir));
        let seed = runtime.layout().profile_dir.clone();
        write_file(&seed.join("Default/Preferences"), "base");
        assert!(runtime.try_reserve_slot());
        assert!(runtime.try_reserve_slot());
        let live_one = runtime.layout().live_profile_dir(1);
        let live_two = runtime.layout().live_profile_dir(2);
        runtime.clone_seed_to(&live_one).unwrap();
        runtime.clone_seed_to(&live_two).unwrap();
        write_file(&live_one.join("Default/One Login"), "one");
        write_file(&live_two.join("Default/Two Login"), "two");

        let one = TaskBrowser::new_managed(
            dummy_mcp_config(),
            1,
            true,
            Some(live_one.clone()),
            runtime.clone(),
        );
        let two = TaskBrowser::new_managed(
            dummy_mcp_config(),
            2,
            true,
            Some(live_two.clone()),
            runtime.clone(),
        );
        one.close().await;
        assert!(seed.join("Default/One Login").is_file());
        assert!(!seed.join("Default/Two Login").exists());
        assert!(!live_one.exists());
        assert_eq!(runtime.active_tasks(), 1);

        two.close().await;
        // The second close replaces the whole seed: its copy is what survives.
        assert!(seed.join("Default/Two Login").is_file());
        assert!(!seed.join("Default/One Login").exists());
        assert!(seed.join("Default/Preferences").is_file());
        assert!(!live_two.exists());
        assert_eq!(runtime.active_tasks(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn isolated_task_browser_closes_without_touching_the_seed() {
        let dir = temp_dir();
        let runtime = Arc::new(test_runtime(&dir));
        let seed = runtime.layout().profile_dir.clone();
        write_file(&seed.join("Default/Preferences"), "base");
        assert!(runtime.try_reserve_slot());
        let browser = TaskBrowser::new_managed(dummy_mcp_config(), 9, false, None, runtime.clone());
        browser.close().await;
        assert_eq!(
            std::fs::read_to_string(seed.join("Default/Preferences")).unwrap(),
            "base"
        );
        assert_eq!(runtime.active_tasks(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn clear_profile_refuses_while_a_browser_is_live() {
        let dir = temp_dir();
        let runtime = Arc::new(test_runtime(&dir));
        let seed = runtime.layout().profile_dir.clone();
        write_file(&seed.join("Default/Cookies"), "cookie");
        let live = runtime.layout().live_profile_dir(4);
        runtime.clone_seed_to(&live).unwrap();
        assert!(runtime.try_reserve_slot());

        let error = runtime.clear_profile().unwrap_err();
        assert!(error.contains("使用中"), "{error}");
        assert!(seed.is_dir());
        assert!(live.is_dir());

        runtime.release_slot();
        let leftover = runtime.layout().live_profile_dir(99);
        write_file(&leftover.join("residual"), "left");
        runtime.clear_profile().unwrap();
        assert!(!seed.exists());
        assert!(!live.exists());
        assert!(!leftover.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_removes_stale_live_copies_and_seed_locks() {
        let dir = temp_dir();
        let layout = BrowserLayout::for_data_dir(&dir);
        write_file(&layout.profile_live_root.join("12/Default/Cookies"), "x");
        write_file(&layout.profile_dir.join("SingletonLock"), "stale");
        write_file(&layout.profile_dir.join("Default/Cookies"), "saved");
        let runtime = test_runtime(&dir);
        assert!(!layout.profile_live_root.join("12").exists());
        assert!(!layout.profile_dir.join("SingletonLock").exists());
        assert!(runtime
            .layout()
            .profile_dir
            .join("Default/Cookies")
            .is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn browser_gate_env(auto_approve: Option<&str>) -> (PathBuf, Arc<RwLock<Settings>>, Db) {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        let settings = Arc::new(RwLock::new(Settings {
            browser_auto_approve: auto_approve.map(str::to_string),
            ..Settings::default()
        }));
        (dir, settings, db)
    }

    fn browser_test_ctx() -> ToolContext {
        let root = std::env::temp_dir();
        ToolContext {
            call_id: "c1".into(),
            cwd: root.clone(),
            host: Arc::new(xgrass_harness::host::StdHostFs::new(&root)),
            shell: Arc::new(xgrass_harness::host::StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        }
    }

    fn browser_call(name: &str, arguments: Value) -> ToolCallRequest {
        ToolCallRequest {
            id: "c1".into(),
            name: name.into(),
            arguments: arguments.to_string(),
        }
    }

    #[test]
    fn browser_origin_keeps_scheme_host_and_port() {
        assert_eq!(
            browser_origin("https://Example.com/path?q=1").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            browser_origin("http://localhost:3000/a").as_deref(),
            Some("http://localhost:3000")
        );
        assert_eq!(browser_origin("about:blank"), None);
        assert_eq!(browser_origin("not a url"), None);
    }

    #[tokio::test]
    async fn browser_default_always_does_not_intercept() {
        let (dir, settings, db) = browser_gate_env(None);
        let (events, _rx) = broadcast::channel(8);
        let approvals: ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let gate = BrowserConsentGate::new(
            settings,
            db,
            events,
            approvals,
            pending_map(),
            1,
            "task".into(),
        );
        let mut args = json!({ "url": "https://example.com/start" });
        let call = browser_call(
            "mcp__playwright__browser_navigate",
            json!({ "url": "https://example.com/start" }),
        );
        let result = tokio::time::timeout(
            Duration::from_millis(500),
            gate.before(&browser_test_ctx(), &call, &mut args),
        )
        .await
        .expect("default always policy must not prompt");
        assert!(result.is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn browser_ask_uses_origin_and_always_persists_it() {
        let (dir, settings, db) = browser_gate_env(Some("ask"));
        let (events, mut rx) = broadcast::channel(8);
        let approvals: ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let gate = BrowserConsentGate::new(
            settings.clone(),
            db.clone(),
            events,
            approvals.clone(),
            pending_map(),
            1,
            "task".into(),
        );
        let ctx = browser_test_ctx();
        // load_tools is plumbing and never prompts.
        let mut load_args = json!({});
        let load = tokio::time::timeout(
            Duration::from_millis(200),
            gate.before(
                &ctx,
                &browser_call("mcp__playwright__load_tools", json!({})),
                &mut load_args,
            ),
        )
        .await
        .unwrap();
        assert!(load.is_ok());

        let url = "https://example.com:8443/path?q=1";
        let call = browser_call("mcp__playwright__browser_navigate", json!({ "url": url }));
        let task = tokio::spawn(async move {
            let mut args = json!({ "url": url });
            gate.before(&ctx, &call, &mut args).await
        });
        let ChatEvent::ApprovalAsk {
            request_id,
            tool_name,
            permissions,
            rememberable,
            ..
        } = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap()
        else {
            panic!("expected approval ask");
        };
        assert_eq!(tool_name, "浏览器");
        assert_eq!(permissions, "https://example.com:8443");
        assert!(rememberable);
        approvals
            .lock()
            .unwrap()
            .remove(&request_id)
            .unwrap()
            .send(ApprovalDecision::Always)
            .unwrap();
        assert!(task.await.unwrap().is_ok());
        assert_eq!(
            settings.read().unwrap().browser_always_allow_origins,
            vec!["https://example.com:8443".to_string()]
        );
        assert_eq!(
            db.load_settings().unwrap().browser_always_allow_origins,
            vec!["https://example.com:8443".to_string()]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn browser_without_url_falls_back_to_last_learned_origin() {
        let (dir, settings, db) = browser_gate_env(Some("ask"));
        let (events, mut rx) = broadcast::channel(8);
        let approvals: ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let gate = BrowserConsentGate::new(
            settings,
            db,
            events,
            approvals.clone(),
            pending_map(),
            1,
            "task".into(),
        );
        let ctx = browser_test_ctx();
        let nav_call = browser_call(
            "mcp__playwright__browser_navigate",
            json!({ "url": "https://docs.example.org/page" }),
        );
        let outcome = gate
            .after(&ctx, &nav_call, ToolOutcome::success("ok"))
            .await;
        assert!(!outcome.is_error);

        let click_call = browser_call("mcp__playwright__browser_click", json!({}));
        let task = tokio::spawn(async move {
            let mut args = json!({});
            gate.before(&ctx, &click_call, &mut args).await
        });
        let ChatEvent::ApprovalAsk {
            request_id,
            tool_name,
            permissions,
            ..
        } = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap()
        else {
            panic!("expected approval ask");
        };
        assert_eq!(tool_name, "浏览器");
        assert_eq!(permissions, "https://docs.example.org");
        approvals
            .lock()
            .unwrap()
            .remove(&request_id)
            .unwrap()
            .send(ApprovalDecision::Allow)
            .unwrap();
        assert!(task.await.unwrap().is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn fail_pending_for_denies_browser_origin_wait_and_dismisses_only_its_request() {
        let (dir, settings, db) = browser_gate_env(Some("ask"));
        let (events, mut rx) = broadcast::channel(8);
        let approvals: ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let runtime = BrowserRuntime::new(&dir, approvals.clone(), events.clone());
        let gate = BrowserConsentGate::new(
            settings,
            db,
            events,
            approvals.clone(),
            runtime.pending_requests(),
            7,
            "task".into(),
        );
        let ctx = browser_test_ctx();
        let url = "https://example.com:8443/path";
        let call = browser_call("mcp__playwright__browser_navigate", json!({ "url": url }));
        let task = tokio::spawn(async move {
            let mut args = json!({ "url": url });
            gate.before(&ctx, &call, &mut args).await
        });
        let ChatEvent::ApprovalAsk { request_id, .. } =
            tokio::time::timeout(Duration::from_secs(2), rx.recv())
                .await
                .unwrap()
                .unwrap()
        else {
            panic!("expected approval ask");
        };
        let (sandbox_tx, mut sandbox_rx) = oneshot::channel();
        approvals
            .lock()
            .unwrap()
            .insert("sandbox-request".into(), sandbox_tx);

        runtime.fail_pending_for(7);
        let outcome = tokio::time::timeout(Duration::from_millis(500), task)
            .await
            .expect("browser consent wait ignored interrupt")
            .unwrap();
        let code = outcome.unwrap_err().error.map(|info| info.code);
        assert_eq!(code.as_deref(), Some("USER_DENIED"));

        let ChatEvent::ApprovalDismiss {
            request_id: dismissed,
        } = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .unwrap()
            .unwrap()
        else {
            panic!("expected approval dismiss");
        };
        assert_eq!(dismissed, request_id);
        assert!(approvals.lock().unwrap().contains_key("sandbox-request"));
        assert!(sandbox_rx.try_recv().is_err());
        runtime.fail_pending_for(99);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
