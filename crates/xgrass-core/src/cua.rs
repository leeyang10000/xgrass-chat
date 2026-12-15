//! Desktop control (Computer Use) through the upstream `cua-driver` sidecar.
//!
//! The driver is a Rust binary (MIT) that speaks MCP over stdio. E1 keeps it
//! outside our address space: one process-wide MCP client, a desktop lease that
//! admits one task at a time, and a consent gate that asks the user before a
//! task touches a new application. The lead never sees any of these tools.

use std::collections::{BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::{oneshot, Notify};
use tracing::{info, warn};
use xgrass_harness::mcp::{
    McpDynamicOptions, McpEventSink, McpManager, McpServerConfig, McpToolFilter, McpTransport,
};
use xgrass_harness::tool::{ToolCallRequest, ToolContext, ToolGate, ToolOutcome};

use crate::chat::{ApprovalDecision, ApprovalRegistry};
use crate::db::Db;
use crate::events::ChatEvent;
use crate::settings::Settings;

/// Pinned Cua Driver release.
///
/// Upgrade procedure:
/// 1. Read the release notes and re-check `cua-driver mcp --help` plus the tool
///    catalog (`tools/list`).
/// 2. Recompute the platform asset hashes in [`CUA_ASSETS`].
/// 3. Bump this constant and [`CUA_MARKER`]; the marker triggers a reinstall.
/// 4. Re-check the deny list in [`cua_tool_filter`] for renamed management or
///    history tools.
/// 5. Run `cargo test -p xgrass-core cua` and the three-platform manual cases.
pub const CUA_DRIVER_VERSION: &str = "0.73.7";

const CUA_MARKER: &str = ".cua-driver-ready";
const CUA_DIR: &str = "cua-driver";
const LEASE_WAIT: Duration = Duration::from_secs(30);
const CONSENT_TIMEOUT: Duration = Duration::from_secs(120);
const PRELOAD_TIMEOUT: Duration = Duration::from_secs(60);
/// Set when the Windows sidecar binary could not be stamped to the host
/// integrity level. Desktop control then stays at Medium and UIPI blocks
/// foreground/restore actions against a High host.
#[cfg(windows)]
static CUA_INTEGRITY_STAMP_FAILED: AtomicBool = AtomicBool::new(false);

/// One pinned release asset: (asset name, sha256).
struct CuaAsset {
    name: &'static str,
    sha256: &'static str,
}

fn cua_asset() -> Option<CuaAsset> {
    let asset = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => CuaAsset {
            name: "cua-driver-rs-0.73.7-windows-x86_64-binary.zip",
            sha256: "6c631eabe1504c613d16567a2df245c441a7f37f11ca7818416e5085f9b2d8c3",
        },
        ("windows", "aarch64") => CuaAsset {
            name: "cua-driver-rs-0.73.7-windows-arm64-binary.zip",
            sha256: "61699be20963de8b535d60717da7c5205e416656da2d4e112dd13ccf46590190",
        },
        ("macos", "x86_64") | ("macos", "aarch64") => CuaAsset {
            name: "cua-driver-rs-0.73.7-darwin-universal-binary.tar.gz",
            sha256: "5a20e20d1decb87a411edbc9bacc5da3496761abd09033a50fba56fe5876c9b9",
        },
        ("linux", "x86_64") => CuaAsset {
            name: "cua-driver-rs-0.73.7-linux-x86_64-binary.tar.gz",
            sha256: "dd1fe766084961b7b13117b87321d7fc501ace870eb2d50330ef94921ba1081e",
        },
        ("linux", "aarch64") => CuaAsset {
            name: "cua-driver-rs-0.73.7-linux-arm64-binary.tar.gz",
            sha256: "78fb9aa5808d9957a5d2fa1f6d65bd490ca1a724806760a71d38c51afd26d680",
        },
        _ => return None,
    };
    Some(asset)
}

fn binary_name() -> &'static str {
    if cfg!(windows) {
        "cua-driver.exe"
    } else {
        "cua-driver"
    }
}

#[derive(Clone, Debug)]
pub struct CuaLayout {
    pub root: PathBuf,
    pub install_dir: PathBuf,
}

impl CuaLayout {
    pub fn for_data_dir(data_dir: &Path) -> Self {
        let root = data_dir.join("runtime").join(CUA_DIR);
        Self {
            install_dir: root.join(CUA_DRIVER_VERSION),
            root,
        }
    }

    fn marker(&self) -> PathBuf {
        self.install_dir.join(CUA_MARKER)
    }

    fn binary(&self) -> PathBuf {
        self.install_dir.join(binary_name())
    }
}

/// Public readiness. `limited` means the driver works but some actions will be
/// refused by the compositor or missing permissions.
#[derive(Clone, Debug, Default)]
pub struct CuaStatus {
    pub state: &'static str,
    pub version: Option<String>,
    pub platform: String,
    pub reason: Option<String>,
    pub notes: Vec<String>,
}

impl CuaStatus {
    pub fn ready(&self) -> bool {
        self.state == "ready" || self.state == "limited"
    }

    pub fn view(&self) -> Value {
        json!({
            "state": self.state,
            "ready": self.ready(),
            "version": self.version,
            "platform": self.platform,
            "reason": self.reason,
            "notes": self.notes,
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

/// Process-wide desktop state. One lease, one MCP client, one approval cache.
pub struct CuaRuntime {
    layout: CuaLayout,
    state: Mutex<InstallState>,
    installing: std::sync::atomic::AtomicBool,
    telemetry_off: std::sync::atomic::AtomicBool,
    manager: tokio::sync::Mutex<Option<(bool, Arc<McpManager>)>>,
    /// Lock-free shadow of `manager` so the sync `DynamicTools::tools` path can
    /// see tools after the async preload.
    cached: std::sync::RwLock<Option<(bool, Arc<McpManager>)>>,
    pub(crate) shared: Arc<CuaShared>,
}

#[derive(Clone)]
struct CuaSettingsStore {
    settings: Arc<RwLock<Settings>>,
    db: Db,
}

/// State shared by the gate, the task runtime and the app-exit sweep.
pub struct CuaShared {
    approvals: ApprovalRegistry,
    events: tokio::sync::broadcast::Sender<ChatEvent>,
    /// `(task_id, app identity) -> allowed`. Session-scoped and revocable.
    allowed: Mutex<HashMap<(i64, String), bool>>,
    /// `task_id -> request_id` for consent prompts still waiting on the user.
    pending: Mutex<HashMap<i64, String>>,
    /// `pid` -> stable identity learned from `list_apps` / `list_windows`.
    apps: Mutex<HashMap<String, String>>,
    /// Global `cuaAutoApprove == always`: allow without prompting.
    auto_approve: AtomicBool,
    /// Persistent stable application identities chosen with "Always allow".
    always_allow: Mutex<BTreeSet<String>>,
    /// Where "Always allow" updates are saved. Absent in unit probes.
    store: Mutex<Option<CuaSettingsStore>>,
    lease: Mutex<Option<Lease>>,
    lease_notify: Notify,
}

#[derive(Clone, Debug)]
struct Lease {
    task_id: i64,
    task_name: String,
}

impl CuaShared {
    fn new(
        approvals: ApprovalRegistry,
        events: tokio::sync::broadcast::Sender<ChatEvent>,
    ) -> Self {
        Self {
            approvals,
            events,
            allowed: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            apps: Mutex::new(HashMap::new()),
            auto_approve: AtomicBool::new(false),
            always_allow: Mutex::new(BTreeSet::new()),
            store: Mutex::new(None),
            lease: Mutex::new(None),
            lease_notify: Notify::new(),
        }
    }

    /// Connect the shared runtime to the saved settings cell so the Settings
    /// pane, the gate and the database stay in sync.
    fn attach_settings(&self, settings: Arc<RwLock<Settings>>, db: Db) {
        let snapshot = settings.read().expect("settings lock").clone();
        *self.store.lock().expect("cua store lock") = Some(CuaSettingsStore { settings, db });
        self.apply_settings(&snapshot);
    }

    fn apply_settings(&self, settings: &Settings) {
        self.auto_approve.store(
            settings.cua_auto_approve_name() == "always",
            Ordering::SeqCst,
        );
        let mut allow = self.always_allow.lock().expect("cua allow lock");
        *allow = settings
            .cua_always_allow_apps
            .iter()
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .collect();
    }

    fn auto_approve(&self) -> bool {
        self.auto_approve.load(Ordering::SeqCst)
    }

    fn is_always_allowed(&self, stable_identity: &str) -> bool {
        self.always_allow
            .lock()
            .expect("cua allow lock")
            .contains(stable_identity)
    }

    fn persist_always(&self, stable_identity: &str) {
        let list: Vec<String> = {
            let mut allow = self.always_allow.lock().expect("cua allow lock");
            allow.insert(stable_identity.to_string());
            allow.iter().cloned().collect()
        };
        self.write_allow_list(list);
    }

    fn revoke_persistent(&self) {
        self.always_allow
            .lock()
            .expect("cua allow lock")
            .clear();
        self.write_allow_list(Vec::new());
    }

    fn write_allow_list(&self, list: Vec<String>) {
        let Some(store) = self.store.lock().expect("cua store lock").clone() else {
            return;
        };
        let mut settings = store.settings.write().expect("settings lock");
        settings.cua_always_allow_apps = list;
        if let Err(error) = Settings::save(&store.db, &settings) {
            warn!("cua: save always-allow list failed: {error}");
        }
    }

    pub fn lease_holder(&self) -> Option<(i64, String)> {
        self.lease
            .lock()
            .expect("cua lease lock")
            .as_ref()
            .map(|lease| (lease.task_id, lease.task_name.clone()))
    }

    /// Take the desktop for one task. Waiting is bounded; the caller gets a
    /// clear "who holds it" error instead of hanging.
    async fn acquire_lease(&self, task_id: i64, task_name: &str) -> Result<(), String> {
        let deadline = Instant::now() + LEASE_WAIT;
        loop {
            {
                let mut lease = self.lease.lock().expect("cua lease lock");
                match lease.as_ref() {
                    Some(current) if current.task_id != task_id => {}
                    Some(_) => {
                        allow_driver_foreground();
                        return Ok(());
                    }
                    None => {
                        *lease = Some(Lease {
                            task_id,
                            task_name: task_name.to_string(),
                        });
                        // DSH restores with ShowWindowAsync + SetForegroundWindow
                        // from its helper. Windows only lets the current
                        // foreground process hand that right to another PID;
                        // grant it while Xgrass is in front.
                        allow_driver_foreground();
                        return Ok(());
                    }
                }
            }
            let now = Instant::now();
            if now >= deadline {
                let holder = self
                    .lease
                    .lock()
                    .expect("cua lease lock")
                    .as_ref()
                    .map(|lease| lease.task_name.clone())
                    .unwrap_or_else(|| "another task".into());
                return Err(format!(
                    "DESKTOP_BUSY: the desktop is controlled by {holder:?}; wait for that task to finish"
                ));
            }
            let notified = self.lease_notify.notified();
            let _ = tokio::time::timeout(deadline - now, notified).await;
        }
    }

    pub fn release_lease(&self, task_id: i64) {
        let mut lease = self.lease.lock().expect("cua lease lock");
        if lease.as_ref().is_some_and(|lease| lease.task_id == task_id) {
            *lease = None;
            drop(lease);
            self.lease_notify.notify_waiters();
        }
    }

    fn is_allowed(&self, task_id: i64, identity: &str) -> Option<bool> {
        self.allowed
            .lock()
            .expect("cua consent lock")
            .get(&(task_id, identity.to_string()))
            .copied()
    }

    fn remember(&self, task_id: i64, identity: &str, allowed: bool) {
        self.allowed
            .lock()
            .expect("cua consent lock")
            .insert((task_id, identity.to_string()), allowed);
    }

    /// Forget every grant for one task (called when the task settles).
    pub fn revoke_task(&self, task_id: i64) {
        self.allowed
            .lock()
            .expect("cua consent lock")
            .retain(|(id, _), _| *id != task_id);
        self.release_lease(task_id);
    }

    /// Forget every session grant, e.g. from a Settings "revoke all".
    pub fn revoke_all(&self) {
        self.allowed.lock().expect("cua consent lock").clear();
    }

    fn clear_pending(&self, task_id: i64, request_id: &str) {
        let mut pending = self.pending.lock().expect("cua pending lock");
        if pending
            .get(&task_id)
            .is_some_and(|current| current == request_id)
        {
            pending.remove(&task_id);
        }
    }

    /// Fail this task's pending desktop consent immediately. Called on every
    /// interrupt so the worker cannot stay parked on a 120s consent wait.
    pub fn fail_pending_for(&self, task_id: i64) {
        let request_id = self
            .pending
            .lock()
            .expect("cua pending lock")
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

    /// Application identities currently allowed for some live task plus the
    /// persistent always-allow list. Shown in Settings.
    pub fn allowed_identities(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .allowed
            .lock()
            .expect("cua consent lock")
            .iter()
            .filter(|(_, allowed)| **allowed)
            .map(|((_, identity), _)| identity.clone())
            .collect();
        names.extend(
            self.always_allow
                .lock()
                .expect("cua allow lock")
                .iter()
                .cloned(),
        );
        names.sort();
        names.dedup();
        names
    }

    fn identity(&self, args: &Value) -> String {
        let pid = args
            .get("pid")
            .and_then(Value::as_i64)
            .or_else(|| args.get("pid").and_then(Value::as_u64).map(|v| v as i64));
        if let Some(pid) = pid {
            if let Some(label) = self
                .apps
                .lock()
                .expect("cua apps lock")
                .get(&pid.to_string())
            {
                return label.clone();
            }
            return format!("pid:{pid}");
        }
        for key in ["bundle_id", "app_id", "application", "app"] {
            if let Some(value) = args.get(key).and_then(Value::as_str) {
                if !value.trim().is_empty() {
                    return format!("{key}:{}", value.trim());
                }
            }
        }
        if let Some(window) = args
            .get("window_id")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        {
            return format!("window:{window}");
        }
        "desktop".into()
    }

    /// Learn pid -> identity from a driver result. This keeps the consent key
    /// stable as executable path / bundle id instead of a window title.
    fn learn_apps(&self, text: &str) {
        let mut cache = self.apps.lock().expect("cua apps lock");
        if let Ok(value) = serde_json::from_str::<Value>(text) {
            // launch_app returns pid + executable/name at the top level *and* a
            // windows array (same shape as list_windows). Prefer the top-level
            // record so the consent key stays the executable, not a window title.
            let apps: Vec<&Value> = if value.get("pid").is_some() {
                vec![&value]
            } else if let Some(apps) = value
                .get("apps")
                .and_then(Value::as_array)
                .or_else(|| value.get("windows").and_then(Value::as_array))
            {
                apps.iter().collect()
            } else {
                Vec::new()
            };
            if !apps.is_empty() {
                for app in apps {
                    let Some(pid) = app
                        .get("pid")
                        .and_then(Value::as_i64)
                        .or_else(|| app.get("pid").and_then(Value::as_u64).map(|v| v as i64))
                    else {
                        continue;
                    };
                    let label = app
                        .get("executable")
                        .and_then(Value::as_str)
                        .or_else(|| app.get("bundle_id").and_then(Value::as_str))
                        .or_else(|| app.get("aumid").and_then(Value::as_str))
                        .or_else(|| app.get("name").and_then(Value::as_str))
                        .or_else(|| app.get("app_name").and_then(Value::as_str))
                        .unwrap_or("unknown app");
                    cache.insert(pid.to_string(), format!("{label} (pid {pid})"));
                }
                return;
            }
        }
        // The driver also prints a compact text list, one app per line:
        //   - Notepad (pid 123)
        //   - C:\path\app.exe (pid 456, frontmost)
        for line in text.lines() {
            let Some(pid_at) = line.find("(pid ") else {
                continue;
            };
            let digits: String = line[pid_at + 5..]
                .chars()
                .take_while(|character| character.is_ascii_digit())
                .collect();
            let Ok(pid) = digits.parse::<i64>() else {
                continue;
            };
            let label = line
                .trim()
                .trim_start_matches("- ")
                .split(" (pid ")
                .next()
                .unwrap_or("unknown app")
                .trim();
            cache.insert(pid.to_string(), format!("{label} (pid {pid})"));
        }
    }

    async fn ask_user(
        &self,
        task_id: i64,
        task_name: &str,
        identity: &str,
        system_input: bool,
    ) -> ApprovalDecision {
        let request_id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = oneshot::channel();
        self.approvals
            .lock()
            .expect("approvals lock")
            .insert(request_id.clone(), tx);
        self.pending
            .lock()
            .expect("cua pending lock")
            .insert(task_id, request_id.clone());
        let justification = if system_input {
            format!(
                "任务「{task_name}」请求用真实键盘/鼠标操作 {identity}。这会直接影响你当前的桌面。"
            )
        } else {
            format!("任务「{task_name}」请求操作应用 {identity}。")
        };
        let _ = self.events.send(ChatEvent::ApprovalAsk {
            request_id: request_id.clone(),
            tool_name: "电脑操作".into(),
            permissions: if system_input {
                "desktop + system input".into()
            } else {
                "desktop".into()
            },
            justification,
            command: None,
            rememberable: true,
        });
        let result = tokio::time::timeout(CONSENT_TIMEOUT, rx).await;
        self.clear_pending(task_id, &request_id);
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

/// Drop the ` (pid N)` suffix from a learned app identity so the persistent
/// allow list survives Chrome (or any app) restarting with a new pid.
fn stable_identity(identity: &str) -> &str {
    if let Some(index) = identity.rfind(" (pid ") {
        let digits = &identity[index + 6..];
        if let Some(digits) = digits.strip_suffix(')') {
            if !digits.is_empty() && digits.chars().all(|character| character.is_ascii_digit()) {
                return identity[..index].trim_end();
            }
        }
    }
    identity
}

/// Per-task gate: desktop lease, consent and the system-input second grant.
pub struct CuaConsentGate {
    shared: Arc<CuaShared>,
    task_id: i64,
    task_name: String,
    allow_system_input: bool,
}

impl CuaConsentGate {
    pub fn new(
        shared: Arc<CuaShared>,
        task_id: i64,
        task_name: String,
        allow_system_input: bool,
    ) -> Self {
        Self {
            shared,
            task_id,
            task_name,
            allow_system_input,
        }
    }
}

fn raw_tool(name: &str) -> Option<String> {
    name.strip_prefix("mcp__cua-driver__").map(str::to_string)
}

/// Whether this call injects OS-level input. Background element actions do not;
/// coordinates, scroll, drag and desktop targets do.
fn needs_system_input(tool: &str, args: &Value) -> bool {
    if matches!(
        tool,
        "scroll"
            | "type_text"
            | "drag"
            | "mouse_click"
            | "mouse_move"
            | "mouse_wheel"
            | "mouse_down"
            | "mouse_up"
            | "set_clipboard"
            | "clipboard_write"
            | "clipboard_read"
            | "paste"
            | "hotkey"
            | "bring_to_front"
            | "set_window_frame"
            | "move_cursor"
    ) {
        return true;
    }
    if args.get("x").and_then(Value::as_f64).is_some()
        || args.get("y").and_then(Value::as_f64).is_some()
        || args.get("coordinate").is_some()
    {
        return true;
    }
    if args
        .get("target")
        .and_then(|target| target.get("kind"))
        .and_then(Value::as_str)
        .is_some_and(|kind| kind == "desktop")
    {
        return true;
    }
    if tool == "run_steps" {
        if let Some(steps) = args.get("steps").and_then(Value::as_array) {
            return steps.iter().any(|step| {
                let name = step.get("tool").and_then(Value::as_str).unwrap_or_default();
                let inner = step.get("args").cloned().unwrap_or_else(|| json!({}));
                needs_system_input(name, &inner)
            });
        }
    }
    false
}

#[async_trait]
impl ToolGate for CuaConsentGate {
    async fn before(
        &self,
        _ctx: &ToolContext,
        call: &ToolCallRequest,
        arguments: &mut Value,
    ) -> Result<(), ToolOutcome> {
        let Some(tool) = raw_tool(&call.name) else {
            return Ok(());
        };
        if tool == "load_tools" {
            return Ok(());
        }
        self.shared
            .acquire_lease(self.task_id, &self.task_name)
            .await
            .map_err(|error| {
                let (code, message) = error
                    .split_once(':')
                    .map(|(code, rest)| (code.trim(), rest.trim()))
                    .unwrap_or(("DESKTOP_UNAVAILABLE", error.as_str()));
                ToolOutcome::failure(&call.name, code, message)
            })?;

        // Keep reads lean by default: the driver already caps the window tree
        // (250 elements) and we skip screenshots unless the caller opts in.
        // Desktop captures are still capped at 1280 px to bound token cost.
        if let Some(object) = arguments.as_object_mut() {
            match tool.as_str() {
                "get_window_state" => {
                    object
                        .entry("include_screenshot")
                        .or_insert_with(|| json!(false));
                }
                "get_desktop_state" => {
                    object
                        .entry("max_image_dimension")
                        .or_insert_with(|| json!(1280));
                }
                _ => {}
            }
        }
        let system_input = needs_system_input(&tool, arguments);
        let identity = self.shared.identity(arguments);
        tracing::info!(
            task_id = self.task_id,
            task = %self.task_name,
            tool = %tool,
            target = %identity,
            system_input,
            "cua action"
        );
        // Listing applications/windows only observes the desktop and is what
        // resolves a stable app identity; it needs the lease but not consent.
        if matches!(tool.as_str(), "list_apps" | "list_windows") {
            return Ok(());
        }
        if system_input && !self.allow_system_input {
            return Err(ToolOutcome::failure(
                &call.name,
                "SYSTEM_INPUT_DENIED",
                "The user disabled real system keyboard/mouse input. Use a background element action, or ask the user to enable it in Settings. Do not retry this call.",
            ));
        }

        let stable = stable_identity(&identity).to_string();
        if self.shared.auto_approve() || self.shared.is_always_allowed(&stable) {
            return Ok(());
        }
        match self.shared.is_allowed(self.task_id, &identity) {
            Some(true) => return Ok(()),
            Some(false) => {
                return Err(ToolOutcome::failure(
                    &call.name,
                    "USER_DENIED",
                    format!(
                        "The user declined desktop access to {identity} for this task. Do not ask again; stop and report that this step needs approval."
                    ),
                ))
            }
            None => {}
        }
        let decision = self
            .shared
            .ask_user(self.task_id, &self.task_name, &identity, system_input)
            .await;
        match decision {
            ApprovalDecision::Deny => {
                self.shared.remember(self.task_id, &identity, false);
                Err(ToolOutcome::failure(
                    &call.name,
                    "USER_DENIED",
                    format!("The user declined desktop access to {identity}. Do not retry; report the blocked step."),
                ))
            }
            ApprovalDecision::Allow => {
                self.shared.remember(self.task_id, &identity, true);
                Ok(())
            }
            ApprovalDecision::Always => {
                self.shared.remember(self.task_id, &identity, true);
                self.shared.persist_always(&stable);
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
        if let Some(tool) = raw_tool(&call.name) {
            if matches!(tool.as_str(), "list_apps" | "list_windows" | "launch_app")
                && !outcome.is_error
            {
                let text = outcome
                    .content
                    .iter()
                    .filter_map(|block| block.as_text())
                    .collect::<Vec<_>>()
                    .join("\n");
                self.shared.learn_apps(&text);
            }
        }
        outcome
    }
}

impl CuaRuntime {
    pub fn new(
        data_dir: &Path,
        approvals: ApprovalRegistry,
        events: tokio::sync::broadcast::Sender<ChatEvent>,
    ) -> Self {
        Self {
            layout: CuaLayout::for_data_dir(data_dir),
            state: Mutex::new(InstallState::Idle),
            installing: std::sync::atomic::AtomicBool::new(false),
            telemetry_off: std::sync::atomic::AtomicBool::new(false),
            manager: tokio::sync::Mutex::new(None),
            cached: std::sync::RwLock::new(None),
            shared: Arc::new(CuaShared::new(approvals, events)),
        }
    }

    pub fn layout(&self) -> &CuaLayout {
        &self.layout
    }

    fn installed_binary(&self) -> Option<PathBuf> {
        let marker_ok = std::fs::read_to_string(self.layout.marker())
            .map(|value| value.trim() == CUA_DRIVER_VERSION)
            .unwrap_or(false);
        if marker_ok && self.layout.binary().is_file() {
            return Some(self.layout.binary());
        }
        // A release build can ship the sidecar under the executable directory.
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                for candidate in [
                    dir.join(binary_name()),
                    dir.join("binaries").join(binary_name()),
                    dir.join("resources").join(binary_name()),
                ] {
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
        std::env::var_os("XGRASS_CUA_DRIVER")
            .map(PathBuf::from)
            .filter(|path| path.is_file())
            .or_else(|| {
                // Debug builds read the sidecar fetched by
                // `scripts/fetch-cua-driver.mjs` instead of re-downloading it.
                #[cfg(debug_assertions)]
                {
                    let triple = match (std::env::consts::OS, std::env::consts::ARCH) {
                        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
                        ("windows", "aarch64") => "aarch64-pc-windows-msvc",
                        ("macos", "x86_64") => "x86_64-apple-darwin",
                        ("macos", "aarch64") => "aarch64-apple-darwin",
                        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
                        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
                        _ => return None,
                    };
                    let suffix = if cfg!(windows) { ".exe" } else { "" };
                    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../src-tauri/binaries")
                        .join(format!("cua-driver-{triple}{suffix}"));
                    return path.is_file().then_some(path);
                }
                #[cfg(not(debug_assertions))]
                {
                    None
                }
            })
    }

    /// Match the sidecar binary's mandatory integrity label to this process so
    /// a High host does not spawn a Medium driver (UIPI would then block
    /// restore / Alt+Tab against the host itself).
    #[cfg(windows)]
    fn ensure_sidecar_integrity(&self) {
        if let Some(binary) = self.installed_binary() {
            match xgrass_sandbox::match_file_integrity_to_process(&binary) {
                Ok(()) => CUA_INTEGRITY_STAMP_FAILED.store(false, Ordering::SeqCst),
                Err(error) => {
                    CUA_INTEGRITY_STAMP_FAILED.store(true, Ordering::SeqCst);
                    warn!(
                        path = %binary.display(),
                        "cua: could not match cua-driver integrity to the host: {error}"
                    );
                }
            }
        }
    }

    /// Cheap status: installed binary plus platform preconditions in the
    /// environment. Permission grants are reported as notes, not hard checks.
    pub fn status(&self) -> CuaStatus {
        let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        let state = self.state.lock().expect("cua state lock").clone();
        if let InstallState::Installing = state {
            return CuaStatus {
                state: "installing",
                version: Some(CUA_DRIVER_VERSION.into()),
                platform,
                reason: None,
                notes: Vec::new(),
            };
        }
        if let InstallState::Failed(reason) = state {
            return CuaStatus {
                state: "failed",
                version: Some(CUA_DRIVER_VERSION.into()),
                platform,
                reason: Some(reason),
                notes: Vec::new(),
            };
        }
        if self.installed_binary().is_none() {
            return CuaStatus {
                state: "not-installed",
                version: Some(CUA_DRIVER_VERSION.into()),
                platform,
                reason: None,
                notes: Vec::new(),
            };
        }
        // Stamp before notes/prompt are built so a High host does not claim
        // matching IL while the sidecar is still Medium.
        #[cfg(windows)]
        self.ensure_sidecar_integrity();
        let (state, reason, notes) = platform_preconditions();
        CuaStatus {
            state,
            version: Some(CUA_DRIVER_VERSION.into()),
            platform,
            reason,
            notes,
        }
    }

    pub fn spawn_install(self: &Arc<Self>, events: tokio::sync::broadcast::Sender<ChatEvent>) {
        use std::sync::atomic::Ordering;
        if self
            .installing
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        if self.installed_binary().is_some() {
            self.installing.store(false, Ordering::SeqCst);
            *self.state.lock().expect("cua state lock") = InstallState::Ready;
            return;
        }
        *self.state.lock().expect("cua state lock") = InstallState::Installing;
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            let result = runtime.install_blocking();
            runtime.installing.store(false, Ordering::SeqCst);
            match result {
                Ok(()) => {
                    *runtime.state.lock().expect("cua state lock") = InstallState::Ready;
                    info!(version = CUA_DRIVER_VERSION, "cua-driver is ready");
                }
                Err(error) => {
                    warn!("cua-driver install failed: {error}");
                    *runtime.state.lock().expect("cua state lock") =
                        InstallState::Failed(error.clone());
                    let _ = events.send(ChatEvent::Error {
                        message: format!("电脑操作组件安装失败：{error}"),
                        log_path: None,
                    });
                }
            }
        });
    }

    pub fn install_blocking(&self) -> Result<(), String> {
        let Some(asset) = cua_asset() else {
            return Err(format!(
                "cua-driver has no build for {}-{}",
                std::env::consts::OS,
                std::env::consts::ARCH
            ));
        };
        std::fs::create_dir_all(&self.layout.install_dir)
            .map_err(|error| format!("create {}: {error}", self.layout.install_dir.display()))?;
        let download = self.layout.root.join(asset.name);
        let url = format!(
            "https://github.com/trycua/cua/releases/download/cua-driver-rs-v{CUA_DRIVER_VERSION}/{}",
            asset.name
        );
        download_file(&url, &download)?;
        let actual = sha256_file(&download)?;
        if actual != asset.sha256 {
            let _ = std::fs::remove_file(&download);
            return Err(format!(
                "sha256 mismatch for {}: expected {}, got {actual}",
                asset.name, asset.sha256
            ));
        }
        extract_archive(&download, &self.layout.install_dir)?;
        let _ = std::fs::remove_file(&download);
        let binary = find_binary(&self.layout.install_dir)
            .ok_or_else(|| format!("cua-driver binary missing after extracting {}", asset.name))?;
        let target = self.layout.binary();
        if binary != target {
            std::fs::copy(&binary, &target).map_err(|error| {
                format!("copy {} to {}: {error}", binary.display(), target.display())
            })?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755));
        }
        self.disable_telemetry_once(&target);
        std::fs::write(self.layout.marker(), CUA_DRIVER_VERSION)
            .map_err(|error| format!("write cua marker: {error}"))?;
        Ok(())
    }

    /// Cua Driver sends content-free product telemetry by default. Turn it off
    /// for a desktop-control tool we ship; the upstream command is idempotent.
    fn disable_telemetry_once(&self, binary: &Path) {
        use std::sync::atomic::Ordering;
        if self.telemetry_off.swap(true, Ordering::SeqCst) {
            return;
        }
        let mut command = Command::new(binary);
        command
            .args(["telemetry", "disable"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide_windows_console(&mut command);
        let _ = command.status();
    }

    /// The process-wide manager. `text_only` is fixed for the process lifetime
    /// of this manager; switching model families restarts it.
    pub async fn manager(&self, text_only: bool) -> Result<Arc<McpManager>, String> {
        let mut manager = self.manager.lock().await;
        if let Some((current_text_only, existing)) = manager.as_ref() {
            if *current_text_only == text_only {
                return Ok(existing.clone());
            }
            // The manager is process-wide and may already serve a live task.
            // Keep it rather than tearing a call out from under that task.
            warn!(
                "cua-driver already runs with text_only={current_text_only}; reusing it for text_only={text_only}"
            );
            return Ok(existing.clone());
        }
        let binary = self
            .installed_binary()
            .ok_or_else(|| "cua-driver is not installed".to_string())?;
        #[cfg(windows)]
        self.ensure_sidecar_integrity();
        self.disable_telemetry_once(&binary);
        let args = vec!["mcp".to_string(), "--direct".to_string()];
        // Do not pass `--text-only`: images that the driver returns are kept
        // long enough for `McpCallTool` to save them under `tasks/{id}/cua/`
        // and replace them with a text note for text-only models.
        if text_only {
            tracing::debug!("cua-driver text-only model: images are degraded in xgrass");
        }
        let mut env = std::collections::BTreeMap::new();
        // `standard` + our own consent gate: the upstream bounded manifest is
        // not required because every action is gated here.
        env.insert("CUA_DRIVER_PERMISSION_MODE".into(), "standard".into());
        let config = McpServerConfig {
            name: crate::capability::CUA_SERVER.into(),
            transport: McpTransport::Stdio {
                command: binary.to_string_lossy().into_owned(),
                args,
                env,
                remove_env: BTreeSet::new(),
                cwd: None,
            },
        };
        let sink: McpEventSink = Arc::new(|_| {});
        let created =
            Arc::new(McpManager::new(vec![config], sink).with_timeout(Duration::from_secs(60)));
        *manager = Some((text_only, created.clone()));
        *self.cached.write().expect("cua cached lock") = Some((text_only, created.clone()));
        allow_driver_foreground();
        Ok(created)
    }

    /// Preload the driver's tools for a task. Failure is reported to the task,
    /// not fatal.
    pub async fn preload(&self, text_only: bool) -> Result<Vec<String>, String> {
        let manager = self.manager(text_only).await?;
        tokio::time::timeout(
            PRELOAD_TIMEOUT,
            manager.load_tools(crate::capability::CUA_SERVER),
        )
        .await
        .map_err(|_| "cua-driver did not answer within 60s".to_string())?
    }

    pub async fn shutdown(&self) {
        let manager = self.manager.lock().await.take();
        *self.cached.write().expect("cua cached lock") = None;
        if let Some((_, manager)) = manager {
            let _ = tokio::time::timeout(Duration::from_secs(5), manager.shutdown()).await;
        }
    }

    pub fn attach_settings(&self, settings: Arc<RwLock<Settings>>, db: Db) {
        self.shared.attach_settings(settings, db);
    }

    pub fn apply_settings(&self, settings: &Settings) {
        self.shared.apply_settings(settings);
    }

    pub fn allowed_apps(&self) -> Vec<String> {
        self.shared.allowed_identities()
    }

    pub fn revoke_all(&self) {
        self.shared.revoke_all();
    }

    pub fn revoke_persistent(&self) {
        self.shared.revoke_persistent();
    }

    /// Release any keys/buttons the driver still holds and run its lifecycle
    /// cleanup. Best-effort: the task is already settled.
    pub async fn end_task_session(&self) {
        let manager = self
            .cached
            .read()
            .expect("cua cached lock")
            .clone()
            .map(|(_, manager)| manager);
        if let Some(manager) = manager {
            let _ = tokio::time::timeout(
                Duration::from_secs(3),
                manager.call_tool(crate::capability::CUA_SERVER, "end_session", json!({})),
            )
            .await;
        }
    }

    /// Worker-facing provider. It returns nothing until the task preloaded the
    /// manager, so a failed preload leaves the model with no desktop tools.
    pub fn dynamic_provider(
        self: &Arc<Self>,
        supports_images: bool,
    ) -> Arc<dyn xgrass_harness::tool::DynamicTools> {
        Arc::new(CuaDynamic {
            runtime: self.clone(),
            supports_images,
        })
    }
}

struct CuaDynamic {
    runtime: Arc<CuaRuntime>,
    supports_images: bool,
}

impl xgrass_harness::tool::DynamicTools for CuaDynamic {
    fn tools(&self) -> Vec<Arc<dyn xgrass_harness::tool::Tool>> {
        let cached = self.runtime.cached.read().expect("cua cached lock").clone();
        let Some((_, manager)) = cached else {
            return Vec::new();
        };
        manager
            .dynamic_provider_with_options(
                Some(vec![crate::capability::CUA_SERVER.to_string()]),
                McpDynamicOptions {
                    supports_images: self.supports_images,
                    filter: cua_tool_filter(),
                },
            )
            .tools()
    }
}

fn cua_tool_filter() -> McpToolFilter {
    let deny = [
        "doctor",
        "status",
        "describe",
        "permissions",
        "update",
        "install",
        "uninstall",
        "install_extension",
        "install_ffmpeg",
        "history_status",
        "history_query",
        "history_delete",
        "start_recording",
        "stop_recording",
        "end_session",
        "get_guide",
        "run_script",
        "get_config",
        "set_config",
        "set_agent_cursor_badge",
        "set_agent_cursor_enabled",
        "set_agent_cursor_motion",
        "set_agent_cursor_theme",
        "get_agent_cursor_state",
        "check_for_update",
        "health_report",
        "debug_window_info",
        "list_sessions",
        "get_session",
        "start_session",
        "kill_app",
        "replay_trajectory",
        "get_accessibility_tree",
        "page",
        "get_browser_state",
        "browser_prepare",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    McpToolFilter {
        allow: None,
        deny,
        deny_prefixes: vec!["browser_".into(), "history_".into()],
    }
}

/// Let cua-driver call `SetForegroundWindow` while Xgrass holds the desktop.
/// Integrity matching is still required: UIPI blocks a Medium driver even
/// with this grant. No-op off Windows.
fn allow_driver_foreground() {
    #[cfg(windows)]
    {
        const ASFW_ANY: u32 = u32::MAX;
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(ASFW_ANY);
        }
    }
}

fn platform_preconditions() -> (&'static str, Option<String>, Vec<String>) {
    #[cfg(target_os = "macos")]
    {
        let version = Command::new("sw_vers")
            .arg("-productVersion")
            .output()
            .ok()
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
            .unwrap_or_default();
        let major = version
            .split('.')
            .next()
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(0);
        if major > 0 && major < 14 {
            return (
                "unavailable",
                Some(format!(
                    "macOS {version} is below the required macOS 14; desktop control stays off"
                )),
                Vec::new(),
            );
        }
        return (
            "ready",
            None,
            vec![
                "Grant Accessibility and Screen Recording to Xgrass Chat in System Settings > Privacy & Security. The first action may also show the driver's own prompt.".into(),
            ],
        );
    }
    #[cfg(windows)]
    {
        const HIGH_INTEGRITY_RID: u32 = 0x3000;
        let host_rid = xgrass_sandbox::process_integrity_rid().ok();
        let host_high = host_rid.is_some_and(|rid| rid >= HIGH_INTEGRITY_RID);
        let mut notes = Vec::new();
        if host_high {
            if CUA_INTEGRITY_STAMP_FAILED.load(Ordering::SeqCst) {
                notes.push(
                    "Xgrass Chat is running elevated (High integrity) but cua-driver could not be stamped to High, so it runs at Medium; Windows UIPI blocks real input and foreground activation against elevated apps. Do not retry Alt+Tab, bring_to_front, or restore from minimize; report the blocked step instead.".into(),
                );
            } else {
                notes.push(
                    "Xgrass Chat is running elevated (High integrity); desktop control runs at High with the host.".into(),
                );
            }
        } else {
            notes.push(
                "Elevated (administrator) apps cannot be controlled by a non-elevated app; run both at the same privilege level.".into(),
            );
        }
        notes.push("UWP keyboard input and WPF/WinUI background mouse input are not supported by the driver.".into());
        notes.push("If the desktop is locked, actions will fail until it is unlocked.".into());
        return ("ready", None, notes);
    }
    #[cfg(target_os = "linux")]
    {
        let display = std::env::var("DISPLAY").unwrap_or_default();
        let wayland = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
        let at_spi = std::env::var("AT_SPI_BUS_ADDRESS").is_ok()
            || std::env::var("DBUS_SESSION_BUS_ADDRESS").is_ok();
        if display.trim().is_empty() && wayland.trim().is_empty() {
            return (
                "unavailable",
                Some(
                    "No DISPLAY or WAYLAND_DISPLAY: there is no desktop session to control".into(),
                ),
                Vec::new(),
            );
        }
        if !at_spi {
            return (
                "unavailable",
                Some(
                    "AT-SPI is not reachable. Install at-spi2-core and enable accessibility for the target app."
                        .into(),
                ),
                Vec::new(),
            );
        }
        if !wayland.trim().is_empty() && display.trim().is_empty() {
            return (
                "limited",
                Some(
                    "Native Wayland: the accessibility tree usually works, but screenshots or input injection may be refused by the compositor."
                        .into(),
                ),
                vec![
                    "For full control use X11 or XWayland. Set CUA_DRIVER_RS_ENABLE_WAYLAND=1 only if your compositor supports it.".into(),
                ],
            );
        }
        return (
            "ready",
            None,
            vec![
                "Linux needs at-spi2-core and XTEST; XWayland sessions are fully supported.".into(),
            ],
        );
    }
    #[allow(unreachable_code)]
    (
        "unavailable",
        Some("unsupported platform".into()),
        Vec::new(),
    )
}

fn download_file(url: &str, destination: &Path) -> Result<(), String> {
    info!(%url, path = %destination.display(), "cua: downloading");
    let client = reqwest::blocking::Client::builder()
        .user_agent("xgrass-chat-cua")
        .timeout(Duration::from_secs(900))
        .build()
        .map_err(|error| format!("build HTTP client: {error}"))?;
    let mut response = client
        .get(url)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| format!("download {url}: {error}"))?;
    let mut file = std::fs::File::create(destination)
        .map_err(|error| format!("create {}: {error}", destination.display()))?;
    std::io::copy(&mut response, &mut file)
        .map_err(|error| format!("write {}: {error}", destination.display()))?;
    file.flush()
        .map_err(|error| format!("flush {}: {error}", destination.display()))?;
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path).map_err(|error| format!("read {}: {error}", path.display()))?;
    let digest = Sha256::digest(&bytes);
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn extract_archive(archive: &Path, destination: &Path) -> Result<(), String> {
    std::fs::create_dir_all(destination)
        .map_err(|error| format!("create {}: {error}", destination.display()))?;
    let mut command = Command::new("tar");
    if archive.extension().and_then(|value| value.to_str()) == Some("zip") {
        command.arg("-xf");
    } else {
        command.arg("-xzf");
    }
    hide_windows_console(&mut command);
    let output = command
        .arg(archive)
        .arg("-C")
        .arg(destination)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("run tar: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        if detail.is_empty() {
            return Err(format!("tar failed for {}", archive.display()));
        }
        return Err(format!("tar failed for {}: {detail}", archive.display()));
    }
    Ok(())
}

/// Keep console-subsystem helpers (`tar.exe`, `cua-driver.exe`, ...) from
/// opening a visible Windows Terminal window when launched from the GUI app.
#[cfg(windows)]
fn hide_windows_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}

#[cfg(not(windows))]
fn hide_windows_console(_command: &mut Command) {}

fn find_binary(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_binary(&path) {
                return Some(found);
            }
        } else if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name == binary_name())
        {
            return Some(path);
        }
    }
    None
}

/// Probe used by Settings. Runs a tiny environment check; it never prompts and
/// never changes permissions.
pub fn probe(data_dir: &Path) -> Value {
    let runtime = CuaRuntime::new(
        data_dir,
        ApprovalRegistry::default(),
        tokio::sync::broadcast::channel(1).0,
    );
    runtime.status().view()
}

/// Platform limitations injected into the worker prompt.
pub fn platform_note() -> String {
    let (state, reason, notes) = platform_preconditions();
    if state == "ready" {
        if notes.is_empty() {
            return String::new();
        }
        return format!("- Platform notes: {}\n", notes.join(" "));
    }
    format!(
        "- This platform is {state}{}. {}\n",
        reason
            .map(|reason| format!(": {reason}"))
            .unwrap_or_default(),
        notes.join(" ")
    )
}

/// Parse the raw tool name from a public MCP name.
pub fn raw_tool_name(name: &str) -> Option<&str> {
    name.strip_prefix("mcp__cua-driver__")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowing_driver_foreground_does_not_panic() {
        allow_driver_foreground();
    }

    #[cfg(windows)]
    #[test]
    fn windows_platform_notes_depend_on_host_integrity_and_stamp() {
        let rid = xgrass_sandbox::process_integrity_rid().unwrap();
        CUA_INTEGRITY_STAMP_FAILED.store(true, Ordering::SeqCst);
        let notes = platform_preconditions().2;
        if rid >= 0x3000 {
            assert!(
                notes.iter().any(|note| note.contains("UIPI")),
                "High host with a failed stamp must warn about UIPI: {notes:?}"
            );
        } else {
            assert!(
                notes
                    .iter()
                    .any(|note| note.contains("same privilege level")),
                "non-High host keeps the generic elevation note: {notes:?}"
            );
        }
        CUA_INTEGRITY_STAMP_FAILED.store(false, Ordering::SeqCst);
        let notes = platform_preconditions().2;
        if rid >= 0x3000 {
            assert!(
                notes.iter().any(|note| note.contains("runs at High")),
                "High host after a successful stamp: {notes:?}"
            );
        }
    }

    #[test]
    fn tool_filter_hides_management_and_history() {
        let filter = cua_tool_filter();
        assert!(filter.permits("get_window_state"));
        assert!(filter.permits("click"));
        assert!(filter.permits("run_steps"));
        assert!(!filter.permits("run_script"));
        assert!(!filter.permits("history_query"));
        assert!(!filter.permits("browser_click"));
        assert!(!filter.permits("permissions"));
        assert!(!filter.permits("kill_app"));
        assert!(!filter.permits("set_config"));
    }

    #[test]
    fn system_input_is_detected_from_coordinates_and_scroll() {
        assert!(needs_system_input("scroll", &json!({})));
        assert!(needs_system_input("type_text", &json!({})));
        assert!(needs_system_input("click", &json!({ "x": 10, "y": 20 })));
        assert!(needs_system_input(
            "click",
            &json!({ "target": { "kind": "desktop", "display_id": "primary" } })
        ));
        assert!(!needs_system_input(
            "click",
            &json!({ "element_token": "s1:2" })
        ));
        assert!(needs_system_input(
            "run_steps",
            &json!({ "steps": [{ "tool": "scroll", "args": {} }] })
        ));
    }

    #[test]
    fn consent_identities_prefer_the_learned_executable() {
        let shared = CuaShared::new(
            Arc::new(Mutex::new(HashMap::new())),
            tokio::sync::broadcast::channel(1).0,
        );
        assert_eq!(shared.identity(&json!({})), "desktop");
        assert_eq!(shared.identity(&json!({ "pid": 42 })), "pid:42");
        assert_eq!(
            shared.identity(&json!({ "bundle_id": "com.apple.Safari" })),
            "bundle_id:com.apple.Safari"
        );
        shared.learn_apps(
            r#"{"apps":[{"pid":42,"executable":"C:\\Windows\\notepad.exe","name":"Notepad"}]}"#,
        );
        assert_eq!(
            shared.identity(&json!({ "pid": 42 })),
            "C:\\Windows\\notepad.exe (pid 42)"
        );
    }

    #[test]
    fn learn_apps_prefers_launch_app_top_level_over_windows() {
        let shared = test_shared();
        shared.learn_apps(
            r#"{"pid":42,"executable":"C:\\Windows\\notepad.exe","name":"Notepad","windows":[{"pid":42,"app_name":"Notepad","title":"Untitled - Notepad"}]}"#,
        );
        assert_eq!(
            shared.identity(&json!({ "pid": 42 })),
            "C:\\Windows\\notepad.exe (pid 42)"
        );
    }

    #[test]
    fn learn_apps_reads_list_windows_app_name() {
        let shared = test_shared();
        shared.learn_apps(
            r#"{"windows":[{"pid":7,"app_name":"Calculator","title":"Calculator"}]}"#,
        );
        assert_eq!(
            shared.identity(&json!({ "pid": 7 })),
            "Calculator (pid 7)"
        );
    }

    #[test]
    fn release_asset_covers_this_platform() {
        assert!(cua_asset().is_some());
        assert_eq!(
            cua_tool_filter().deny_prefixes,
            vec!["browser_".to_string(), "history_".to_string()]
        );
    }

    fn test_shared() -> Arc<CuaShared> {
        Arc::new(CuaShared::new(
            Arc::new(Mutex::new(HashMap::new())),
            tokio::sync::broadcast::channel(1).0,
        ))
    }

    fn test_ctx() -> ToolContext {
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

    async fn authorized_args(
        gate: &CuaConsentGate,
        shared: &CuaShared,
        name: &str,
        args: Value,
    ) -> Value {
        use xgrass_harness::tool::ToolGate;
        let mut args = args;
        let identity = shared.identity(&args);
        shared.remember(1, &identity, true);
        gate.before(
            &test_ctx(),
            &ToolCallRequest {
                id: "c1".into(),
                name: name.into(),
                arguments: "{}".into(),
            },
            &mut args,
        )
        .await
        .unwrap();
        args
    }

    async fn denied_code(gate: &CuaConsentGate, name: &str, args: Value) -> Option<String> {
        use xgrass_harness::tool::ToolGate;
        let root = std::env::temp_dir();
        let ctx = ToolContext {
            call_id: "c1".into(),
            cwd: root.clone(),
            host: Arc::new(xgrass_harness::host::StdHostFs::new(&root)),
            shell: Arc::new(xgrass_harness::host::StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        };
        let mut args = args;
        let error = gate
            .before(
                &ctx,
                &ToolCallRequest {
                    id: "c1".into(),
                    name: name.into(),
                    arguments: "{}".into(),
                },
                &mut args,
            )
            .await
            .unwrap_err();
        error.error.map(|info| info.code)
    }

    #[tokio::test]
    async fn system_input_is_refused_before_consent_when_disabled() {
        let gate = CuaConsentGate::new(test_shared(), 1, "task".into(), false);
        assert_eq!(
            denied_code(&gate, "mcp__cua-driver__scroll", json!({}))
                .await
                .as_deref(),
            Some("SYSTEM_INPUT_DENIED")
        );
        assert_eq!(
            denied_code(&gate, "mcp__cua-driver__click", json!({ "x": 1, "y": 2 }))
                .await
                .as_deref(),
            Some("SYSTEM_INPUT_DENIED")
        );
    }

    #[tokio::test]
    async fn gate_defaults_get_window_state_to_no_screenshot_and_driver_tree_caps() {
        let shared = test_shared();
        let gate = CuaConsentGate::new(shared.clone(), 1, "task".into(), false);
        let args = authorized_args(
            &gate,
            &shared,
            "mcp__cua-driver__get_window_state",
            json!({ "pid": 42 }),
        )
        .await;
        assert_eq!(args.get("include_screenshot"), Some(&json!(false)));
        assert!(args.get("max_elements").is_none(), "{args}");
        assert!(args.get("max_depth").is_none(), "{args}");
    }

    #[tokio::test]
    async fn gate_keeps_caller_screenshot_and_element_overrides() {
        let shared = test_shared();
        let gate = CuaConsentGate::new(shared.clone(), 1, "task".into(), false);
        let args = authorized_args(
            &gate,
            &shared,
            "mcp__cua-driver__get_window_state",
            json!({ "pid": 42, "include_screenshot": true, "max_elements": 500 }),
        )
        .await;
        assert_eq!(args.get("include_screenshot"), Some(&json!(true)));
        assert_eq!(args.get("max_elements"), Some(&json!(500)));
    }

    #[tokio::test]
    async fn gate_caps_desktop_capture_dimension() {
        let shared = test_shared();
        let gate = CuaConsentGate::new(shared.clone(), 1, "task".into(), false);
        let args = authorized_args(
            &gate,
            &shared,
            "mcp__cua-driver__get_desktop_state",
            json!({}),
        )
        .await;
        assert_eq!(args.get("max_image_dimension"), Some(&json!(1280)));
    }

    #[tokio::test]
    async fn after_learns_launch_app_identity() {
        let shared = test_shared();
        let gate = CuaConsentGate::new(shared.clone(), 1, "task".into(), false);
        let outcome = gate
            .after(
                &test_ctx(),
                &ToolCallRequest {
                    id: "c1".into(),
                    name: "mcp__cua-driver__launch_app".into(),
                    arguments: "{}".into(),
                },
                ToolOutcome::success(
                    r#"{"pid":42,"executable":"C:\\Windows\\notepad.exe","name":"Notepad","windows":[{"pid":42,"app_name":"Notepad","title":"Untitled - Notepad"}]}"#,
                ),
            )
            .await;
        assert!(!outcome.is_error);
        assert_eq!(
            shared.identity(&json!({ "pid": 42 })),
            "C:\\Windows\\notepad.exe (pid 42)"
        );
    }

    #[tokio::test]
    async fn fresh_status_reports_not_installed() {
        let dir = std::env::temp_dir().join(format!("xgrass-cua-{}", uuid::Uuid::new_v4()));
        let status = CuaRuntime::new(
            &dir,
            Arc::new(Mutex::new(HashMap::new())),
            tokio::sync::broadcast::channel(1).0,
        )
        .status();
        assert_eq!(status.state, "not-installed");
        assert!(!status.ready());
    }

    #[tokio::test]
    async fn grants_are_session_scoped_and_revocable() {
        let shared = test_shared();
        shared.remember(1, "app:calc", true);
        shared.remember(2, "app:calc", false);
        assert_eq!(shared.is_allowed(1, "app:calc"), Some(true));
        assert_eq!(shared.is_allowed(2, "app:calc"), Some(false));
        assert_eq!(shared.allowed_identities(), vec!["app:calc".to_string()]);
        shared.revoke_task(1);
        assert_eq!(shared.is_allowed(1, "app:calc"), None);
        // Another task's denial is unaffected.
        assert_eq!(shared.is_allowed(2, "app:calc"), Some(false));
        shared.revoke_all();
        assert_eq!(shared.is_allowed(2, "app:calc"), None);
    }

    #[tokio::test]
    async fn lease_is_exclusive_and_released_by_its_owner() {
        let shared = CuaShared::new(
            Arc::new(Mutex::new(HashMap::new())),
            tokio::sync::broadcast::channel(1).0,
        );
        shared.acquire_lease(1, "first").await.unwrap();
        assert_eq!(shared.lease_holder().unwrap().0, 1);
        let blocked =
            tokio::time::timeout(Duration::from_millis(50), shared.acquire_lease(2, "second"))
                .await;
        assert!(blocked.is_err());
        shared.release_lease(2);
        assert_eq!(shared.lease_holder().unwrap().0, 1);
        shared.release_lease(1);
        assert!(shared.lease_holder().is_none());
    }

    fn temp_shared_with_store() -> (PathBuf, Db, Arc<RwLock<Settings>>) {
        let dir = std::env::temp_dir().join(format!("xgrass-cua-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        let settings = Arc::new(RwLock::new(Settings::default()));
        (dir, db, settings)
    }

    #[test]
    fn stable_identity_strips_only_the_pid_suffix() {
        assert_eq!(
            stable_identity("C:\\Program Files\\Chrome\\chrome.exe (pid 1234)"),
            "C:\\Program Files\\Chrome\\chrome.exe"
        );
        assert_eq!(
            stable_identity("bundle_id:com.apple.Safari"),
            "bundle_id:com.apple.Safari"
        );
        assert_eq!(stable_identity("pid:42"), "pid:42");
    }

    #[tokio::test]
    async fn global_always_allows_without_prompt_but_checks_system_input() {
        let shared = test_shared();
        shared.apply_settings(&Settings {
            cua_auto_approve: Some("always".into()),
            ..Settings::default()
        });
        let gate = CuaConsentGate::new(shared.clone(), 1, "task".into(), false);
        let mut args = json!({ "pid": 42 });
        let result = tokio::time::timeout(
            Duration::from_millis(500),
            gate.before(
                &test_ctx(),
                &ToolCallRequest {
                    id: "c1".into(),
                    name: "mcp__cua-driver__get_window_state".into(),
                    arguments: "{}".into(),
                },
                &mut args,
            ),
        )
        .await
        .expect("global always must not wait for approval");
        assert!(result.is_ok());
        assert_eq!(
            denied_code(&gate, "mcp__cua-driver__scroll", json!({}))
                .await
                .as_deref(),
            Some("SYSTEM_INPUT_DENIED")
        );
    }

    #[tokio::test]
    async fn persisted_stable_identity_allows_without_prompt_across_pids() {
        let shared = test_shared();
        shared.apply_settings(&Settings {
            cua_always_allow_apps: vec!["C:\\Windows\\notepad.exe".into()],
            ..Settings::default()
        });
        shared.learn_apps(
            r#"{"apps":[{"pid":99,"executable":"C:\\Windows\\notepad.exe","name":"Notepad"}]}"#,
        );
        let gate = CuaConsentGate::new(shared.clone(), 1, "task".into(), false);
        let mut args = json!({ "pid": 99 });
        let result = tokio::time::timeout(
            Duration::from_millis(500),
            gate.before(
                &test_ctx(),
                &ToolCallRequest {
                    id: "c1".into(),
                    name: "mcp__cua-driver__get_window_state".into(),
                    arguments: "{}".into(),
                },
                &mut args,
            ),
        )
        .await
        .expect("persistent allow hit must not prompt");
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn always_allow_persists_stable_identity_without_pid() {
        let dir = std::env::temp_dir().join(format!("xgrass-cua-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        let (events, mut rx) = tokio::sync::broadcast::channel(8);
        let approvals: ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let shared = Arc::new(CuaShared::new(approvals.clone(), events));
        let settings = Arc::new(RwLock::new(Settings::default()));
        shared.attach_settings(settings.clone(), db.clone());
        shared.learn_apps(
            r#"{"apps":[{"pid":42,"executable":"C:\\Windows\\notepad.exe","name":"Notepad"}]}"#,
        );
        let gate = CuaConsentGate::new(shared.clone(), 1, "task".into(), false);
        let call = ToolCallRequest {
            id: "c1".into(),
            name: "mcp__cua-driver__get_window_state".into(),
            arguments: r#"{"pid":42}"#.into(),
        };
        let ctx = test_ctx();
        let task = tokio::spawn(async move {
            let mut args = json!({ "pid": 42 });
            gate.before(&ctx, &call, &mut args).await
        });
        let event = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
        let ChatEvent::ApprovalAsk {
            request_id,
            rememberable,
            ..
        } = event
        else {
            panic!("expected approval ask");
        };
        assert!(rememberable);
        approvals
            .lock()
            .unwrap()
            .remove(&request_id)
            .unwrap()
            .send(ApprovalDecision::Always)
            .unwrap();
        assert!(task.await.unwrap().is_ok());
        let expected = vec!["C:\\Windows\\notepad.exe".to_string()];
        assert_eq!(settings.read().unwrap().cua_always_allow_apps, expected);
        assert_eq!(db.load_settings().unwrap().cua_always_allow_apps, expected);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn allow_once_is_still_session_scoped() {
        let dir = std::env::temp_dir().join(format!("xgrass-cua-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        let (events, mut rx) = tokio::sync::broadcast::channel(8);
        let approvals: ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let shared = Arc::new(CuaShared::new(approvals.clone(), events));
        let settings = Arc::new(RwLock::new(Settings::default()));
        shared.attach_settings(settings.clone(), db.clone());
        shared.learn_apps(
            r#"{"apps":[{"pid":42,"executable":"C:\\Windows\\notepad.exe","name":"Notepad"}]}"#,
        );
        let gate = CuaConsentGate::new(shared.clone(), 1, "task".into(), false);
        let call = ToolCallRequest {
            id: "c1".into(),
            name: "mcp__cua-driver__get_window_state".into(),
            arguments: r#"{"pid":42}"#.into(),
        };
        let ctx = test_ctx();
        let task = tokio::spawn(async move {
            let mut args = json!({ "pid": 42 });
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
        approvals
            .lock()
            .unwrap()
            .remove(&request_id)
            .unwrap()
            .send(ApprovalDecision::Allow)
            .unwrap();
        assert!(task.await.unwrap().is_ok());
        assert!(settings.read().unwrap().cua_always_allow_apps.is_empty());
        assert!(db.load_settings().unwrap().cua_always_allow_apps.is_empty());
        assert_eq!(
            shared.is_allowed(1, "C:\\Windows\\notepad.exe (pid 42)"),
            Some(true)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn fail_pending_for_denies_cua_wait_and_dismisses_only_its_request() {
        let (events, mut rx) = tokio::sync::broadcast::channel(8);
        let approvals: ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let shared = Arc::new(CuaShared::new(approvals.clone(), events));
        let waiter = {
            let shared = shared.clone();
            tokio::spawn(async move { shared.ask_user(42, "task", "app:calc", false).await })
        };
        let ChatEvent::ApprovalAsk { request_id, .. } =
            tokio::time::timeout(Duration::from_secs(2), rx.recv())
                .await
                .unwrap()
                .unwrap()
        else {
            panic!("expected approval ask");
        };
        // A sandbox-shaped approval in the same registry must stay untouched.
        let (sandbox_tx, mut sandbox_rx) = oneshot::channel();
        approvals
            .lock()
            .unwrap()
            .insert("sandbox-request".into(), sandbox_tx);

        let started = Instant::now();
        shared.fail_pending_for(42);
        let decision = tokio::time::timeout(Duration::from_millis(500), waiter)
            .await
            .expect("cua consent wait ignored interrupt")
            .unwrap();
        assert_eq!(decision, ApprovalDecision::Deny);
        assert!(started.elapsed() < Duration::from_secs(1));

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
        // Another task's interrupt is a no-op for this pending map.
        shared.fail_pending_for(99);
    }

    #[tokio::test]
    async fn revoke_persistent_clears_memory_and_disk() {
        let (_dir, db, settings) = temp_shared_with_store();
        let shared = test_shared();
        shared.attach_settings(settings.clone(), db.clone());
        shared.persist_always("C:\\Windows\\notepad.exe");
        assert_eq!(
            settings.read().unwrap().cua_always_allow_apps,
            vec!["C:\\Windows\\notepad.exe".to_string()]
        );
        shared.revoke_persistent();
        assert!(!shared.is_always_allowed("C:\\Windows\\notepad.exe"));
        assert!(settings.read().unwrap().cua_always_allow_apps.is_empty());
        assert!(db.load_settings().unwrap().cua_always_allow_apps.is_empty());
    }
}
