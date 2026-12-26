//! Host-owned local browser engine (system Chrome/Edge over loopback CDP).
//!
//! One process-wide host manages at most two independent browser instances:
//! the user's private instance and the shared worker instance. Both launch on
//! demand with their own dedicated `user-data-dir`, lock file and CDP socket.
//! Worker tasks share the worker instance's native persistent default context
//! when login persistence is on, or get an isolated temporary CDP browser
//! context each when persistence is off.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc, oneshot, Mutex as AsyncMutex};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};
use tracing::{info, warn};
use xgrass_app::{
    codes, AppBrowserHost, AppError, AppKey, AppManager, BrowserStreamMessage,
    BrowserStreamOptions, BrowserStreamOutbound,
};
use xgrass_harness::tool::{ToolContext, ToolOutcome};

use crate::browser::{
    effective_headless, has_display, resolve_browser_executable, BrowserExecutable, BROWSER_BUSY,
    BROWSER_EXITED, BROWSER_NOT_INSTALLED, BROWSER_PROFILE_INCOMPATIBLE, BROWSER_RESTART_REQUIRED,
    BROWSER_SANDBOX_FAILED, BROWSER_START_TIMEOUT, MAX_LIVE_BROWSERS, START_TIMEOUT, STOP_TIMEOUT,
};
use crate::chat::{ApprovalDecision, ApprovalRegistry};
use crate::db::Db;
use crate::events::ChatEvent;
use crate::settings::Settings;

const MAX_WS_PAYLOAD: usize = 32 * 1024;
const MAX_TEXT_INPUT: usize = 8192;
const CONSENT_TIMEOUT: Duration = Duration::from_secs(120);
const CDP_CALL_TIMEOUT: Duration = Duration::from_secs(12);

pub(crate) const BROWSER_MCP_TOOLS: [&str; 8] = [
    "create",
    "list",
    "navigate",
    "snapshot",
    "click",
    "type",
    "close",
    "screenshot",
];

pub(crate) fn browser_mcp_tool_names(server: &str) -> Vec<String> {
    BROWSER_MCP_TOOLS
        .iter()
        .map(|tool| format!("mcp__{server}__{tool}"))
        .collect()
}

// ---------------------------------------------------------------------------
// CDP transport

#[derive(Debug, Clone)]
pub(crate) struct CdpError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub(crate) struct CdpEvent {
    pub instance: InstanceKind,
    pub session_id: Option<String>,
    pub method: String,
    pub params: Value,
}

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Cdp {
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, oneshot::Sender<Result<Value, CdpError>>>>,
    events: broadcast::Sender<CdpEvent>,
    outgoing: mpsc::UnboundedSender<Message>,
    closed: AtomicBool,
    port: u16,
}

impl Cdp {
    async fn connect(
        instance: InstanceKind,
        url: &str,
        events: broadcast::Sender<CdpEvent>,
    ) -> Result<Arc<Self>, CdpError> {
        let parsed = reqwest::Url::parse(url).map_err(|error| CdpError {
            code: "CDP_INVALID_URL".into(),
            message: error.to_string(),
        })?;
        let port = parsed.port().ok_or_else(|| CdpError {
            code: "CDP_INVALID_URL".into(),
            message: "CDP URL has no port".into(),
        })?;
        let (ws, _) = connect_async(url).await.map_err(|error| CdpError {
            code: "CDP_CONNECT_FAILED".into(),
            message: error.to_string(),
        })?;
        let (outgoing, mut out_rx) = mpsc::unbounded_channel::<Message>();
        let cdp = Arc::new(Self {
            next_id: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            events,
            outgoing,
            closed: AtomicBool::new(false),
            port,
        });
        let reader = cdp.clone();
        tokio::spawn(async move {
            let _ = instance;
            let mut ws: Ws = ws;
            loop {
                tokio::select! {
                    outbound = out_rx.recv() => {
                        let Some(message) = outbound else { break };
                        if ws.send(message).await.is_err() {
                            break;
                        }
                    }
                    incoming = ws.next() => {
                        match incoming {
                            Some(Ok(Message::Text(text))) => {
                                if let Ok(value) = serde_json::from_str::<Value>(&text) {
                                    if let Some(id) = value.get("id").and_then(Value::as_u64) {
                                        let sender = reader.pending.lock().expect("cdp pending").remove(&id);
                                        if let Some(sender) = sender {
                                            let result = if let Some(error) = value.get("error") {
                                                Err(CdpError {
                                                    code: error.get("code").and_then(Value::as_u64).map(|code| format!("CDP_{code}")).unwrap_or_else(|| "CDP_ERROR".into()),
                                                    message: error.get("message").and_then(Value::as_str).unwrap_or("CDP error").to_string(),
                                                })
                                            } else {
                                                Ok(value.get("result").cloned().unwrap_or(Value::Null))
                                            };
                                            let _ = sender.send(result);
                                        }
                                    } else if let Some(method) = value.get("method").and_then(Value::as_str) {
                                        let event = CdpEvent {
                                            instance,
                                            session_id: value.get("sessionId").and_then(Value::as_str).map(str::to_string),
                                            method: method.to_string(),
                                            params: value.get("params").cloned().unwrap_or(Value::Null),
                                        };
                                        let _ = reader.events.send(event);
                                    }
                                }
                            }
                            Some(Ok(Message::Ping(payload))) => {
                                let _ = reader.outgoing.send(Message::Pong(payload));
                            }
                            Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                            Some(Ok(_)) => {}
                        }
                    }
                }
            }
            reader.closed.store(true, Ordering::SeqCst);
            let pending: Vec<_> = reader
                .pending
                .lock()
                .expect("cdp pending")
                .drain()
                .map(|(_, sender)| sender)
                .collect();
            for sender in pending {
                let _ = sender.send(Err(CdpError {
                    code: "CDP_CLOSED".into(),
                    message: "browser connection closed".into(),
                }));
            }
        });
        Ok(cdp)
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn port(&self) -> u16 {
        self.port
    }

    async fn call(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, CdpError> {
        if self.is_closed() {
            return Err(CdpError {
                code: "CDP_CLOSED".into(),
                message: "browser connection closed".into(),
            });
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().expect("cdp pending").insert(id, tx);
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        if self
            .outgoing
            .send(Message::Text(message.to_string().into()))
            .is_err()
        {
            self.pending.lock().expect("cdp pending").remove(&id);
            return Err(CdpError {
                code: "CDP_CLOSED".into(),
                message: "browser connection closed".into(),
            });
        }
        match tokio::time::timeout(CDP_CALL_TIMEOUT, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(CdpError {
                code: "CDP_CLOSED".into(),
                message: "browser connection closed".into(),
            }),
            Err(_) => {
                self.pending.lock().expect("cdp pending").remove(&id);
                Err(CdpError {
                    code: "CDP_TIMEOUT".into(),
                    message: format!("CDP {method} timed out"),
                })
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Instances

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum InstanceKind {
    User,
    Worker,
}

impl InstanceKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Worker => "worker",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InstanceConfig {
    headless: bool,
    executable: BrowserExecutable,
    persist_login: bool,
    profile_dir: PathBuf,
    temp_profile: bool,
}

impl InstanceConfig {
    fn same_launch(&self, other: &Self) -> bool {
        self.headless == other.headless
            && self.executable.path == other.executable.path
            && self.executable.brand == other.executable.brand
            && self.persist_login == other.persist_login
            && self.profile_dir == other.profile_dir
    }
}

struct Instance {
    kind: InstanceKind,
    config: InstanceConfig,
    cdp: Arc<Cdp>,
    child: AsyncMutex<Option<Box<dyn process_wrap::tokio::ChildWrapper>>>,
    pid: u32,
    lock_path: PathBuf,
    profile_dir: PathBuf,
    temp_profile: bool,
    stopping: AtomicBool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TabOwner {
    User,
    Worker(i64),
}

impl TabOwner {
    fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Worker(_) => "worker",
        }
    }
    fn task_id(self) -> Option<i64> {
        match self {
            Self::User => None,
            Self::Worker(task) => Some(task),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TabController {
    Agent,
    User,
}

impl TabController {
    fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::User => "user",
        }
    }
}

struct TabRecord {
    id: String,
    owner: TabOwner,
    controller: TabController,
    instance: InstanceKind,
    context_id: Option<String>,
    target_id: String,
    session_id: String,
    url: String,
    title: String,
    doc_version: u64,
    refs: HashMap<String, u64>,
    last_ref_seq: u64,
}

impl TabRecord {
    fn json(&self) -> Value {
        json!({
            "id": self.id,
            "owner": self.owner.as_str(),
            "controller": self.controller.as_str(),
            "taskId": self.owner.task_id(),
            "title": self.title,
            "url": self.url,
            "active": false,
        })
    }
}

struct WorkerTaskState {
    context_id: Option<String>,
}

#[derive(Debug, Clone)]
enum HostEvent {
    TabsChanged,
    TabUpdated(String),
    TabClosed(String),
    Revoked,
}

struct HostState {
    app_generation: u64,
    instances: HashMap<InstanceKind, Arc<Instance>>,
    tabs: HashMap<String, TabRecord>,
    worker_tasks: HashMap<i64, WorkerTaskState>,
}

pub(crate) struct HostInner {
    pub(crate) data_dir: PathBuf,
    pub(crate) settings: Arc<RwLock<Settings>>,
    pub(crate) db: Db,
    pub(crate) events: crate::events::ChatEventBus,
    pub(crate) approvals: ApprovalRegistry,
    state: Mutex<HostState>,
    launch_locks: Mutex<HashMap<InstanceKind, Arc<AsyncMutex<()>>>>,
    cdp_events: broadcast::Sender<CdpEvent>,
    host_events: broadcast::Sender<HostEvent>,
    /// `(task_id, origin) -> allowed` for this process's session decisions.
    consent: Mutex<HashMap<(i64, String), bool>>,
    /// `task_id -> request_id` for pending origin consents.
    pending: Mutex<HashMap<i64, String>>,
    shutting_down: AtomicBool,
    /// One WebRTC encoder lease for the whole node.
    rtc: crate::browser_rtc::RtcRegistry,
    stream_ids: AtomicU64,
}

pub struct BrowserHost {
    pub(crate) inner: Arc<HostInner>,
}

impl BrowserHost {
    /// Create the host and its two dedicated profile locations. Removes stale
    /// lock files and old debugging ports from previous crashed processes.
    pub fn new(
        data_dir: &Path,
        settings: Arc<RwLock<Settings>>,
        db: Db,
        events: impl Into<crate::events::ChatEventBus>,
        approvals: ApprovalRegistry,
    ) -> Arc<Self> {
        let events = events.into();
        let runtime = data_dir.join("runtime");
        let _ = std::fs::create_dir_all(&runtime);
        cleanup_stale_files(&runtime);
        let (cdp_events, _) = broadcast::channel(2048);
        let (host_events, _) = broadcast::channel(256);
        let inner = Arc::new(HostInner {
            data_dir: data_dir.to_path_buf(),
            settings,
            db,
            events,
            approvals,
            state: Mutex::new(HostState {
                app_generation: 1,
                instances: HashMap::new(),
                tabs: HashMap::new(),
                worker_tasks: HashMap::new(),
            }),
            launch_locks: Mutex::new(HashMap::new()),
            cdp_events,
            host_events,
            consent: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            shutting_down: AtomicBool::new(false),
            rtc: crate::browser_rtc::RtcRegistry::new(),
            stream_ids: AtomicU64::new(1),
        });
        if tokio::runtime::Handle::try_current().is_ok() {
            let task_inner = inner.clone();
            tokio::spawn(async move {
                global_event_loop(task_inner).await;
            });
        }
        Arc::new(Self { inner })
    }

    pub(crate) fn inner(&self) -> Arc<HostInner> {
        self.inner.clone()
    }

    pub(crate) fn app_generation(&self) -> u64 {
        self.inner.state.lock().expect("host state").app_generation
    }

    /// Settings-facing status: engine readiness separate from enabled and
    /// running state.
    pub fn status_view(&self) -> Value {
        let settings = self.inner.settings.read().expect("settings lock").clone();
        let resolution = resolve_browser_executable(
            Some(&self.inner.data_dir),
            settings.browser_executable_path(),
        );
        let mut view = crate::browser::engine_status_view(&resolution, settings.browser_headless());
        let state = self.inner.state.lock().expect("host state");
        let worker_tasks = state.worker_tasks.len();
        let user_tabs = state
            .tabs
            .values()
            .filter(|tab| tab.owner == TabOwner::User)
            .count();
        let worker_tabs = state.tabs.len() - user_tabs;
        let running = state
            .instances
            .keys()
            .map(|kind| kind.as_str())
            .collect::<Vec<_>>();
        let restart_required =
            state.instances.iter().any(|(kind, instance)| {
                match desired_config(&self.inner.data_dir, &settings, *kind) {
                    Ok(config) => !config.same_launch(&instance.config),
                    Err(_) => true,
                }
            });
        if let Some(object) = view.as_object_mut() {
            object.insert("enabled".into(), json!(settings.browser_enabled()));
            object.insert("running".into(), json!(!running.is_empty()));
            object.insert("instances".into(), json!(running));
            object.insert("activeTasks".into(), json!(worker_tasks));
            object.insert("userTabs".into(), json!(user_tabs));
            object.insert("workerTabs".into(), json!(worker_tabs));
            object.insert("busy".into(), json!(worker_tasks > 0 || worker_tabs > 0));
            object.insert(
                "persistLogin".into(),
                json!(settings.browser_persist_login()),
            );
            object.insert("restartRequired".into(), json!(restart_required));
        }
        view
    }

    pub fn active_worker_tasks(&self) -> usize {
        self.inner
            .state
            .lock()
            .expect("host state")
            .worker_tasks
            .len()
    }

    pub fn is_running(&self) -> bool {
        !self
            .inner
            .state
            .lock()
            .expect("host state")
            .instances
            .is_empty()
    }

    /// Fail one task's pending origin consent immediately.
    pub fn fail_pending_for(&self, task_id: i64) {
        fail_pending_for(&self.inner, task_id);
    }

    /// Prepare a login-persistence mode change. Refused while worker tasks or
    /// worker tabs are active; otherwise closes the worker instance while
    /// holding the launch lock so the next task starts under the new mode.
    pub async fn switch_persist_mode(&self, target: bool) -> Result<(), AppError> {
        {
            let state = self.inner.state.lock().expect("host state");
            if state.worker_tasks.values().next().is_some()
                || state
                    .tabs
                    .values()
                    .any(|tab| matches!(tab.owner, TabOwner::Worker(_)))
            {
                return Err(AppError::new(
                    codes::BROWSER_BUSY,
                    "browser automation is in use by running tasks; finish tasks before changing login persistence",
                ));
            }
        }
        let lock = launch_lock(&self.inner, InstanceKind::Worker);
        let _guard = lock.lock().await;
        let instance = self
            .inner
            .state
            .lock()
            .expect("host state")
            .instances
            .remove(&InstanceKind::Worker);
        if let Some(instance) = instance {
            stop_instance(instance).await;
        }
        let _ = target;
        Ok(())
    }

    /// Immediately invalidate every existing worker Browser MCP provider
    /// handle (used when automation is disabled or the app run stops). The
    /// async cleanup releases tabs/contexts afterwards.
    pub(crate) fn invalidate_run_generation(&self) {
        let mut state = self.inner.state.lock().expect("host state");
        state.app_generation = state.app_generation.wrapping_add(1).max(1);
    }

    /// Release all worker tabs and contexts (used when automation is disabled
    /// in settings). The user's private instance and tabs stay untouched.
    pub async fn disable_worker_automation(&self) {
        self.invalidate_run_generation();
        release_all_worker(&self.inner).await;
    }

    /// Clear the dedicated Xgrass worker profile and old write-back leftovers.
    /// Refused while any worker task/tab is active. The user profile is never
    /// touched.
    pub async fn clear_worker_profile(&self) -> Result<(), String> {
        {
            let state = self.inner.state.lock().expect("host state");
            if !state.worker_tasks.is_empty()
                || state
                    .tabs
                    .values()
                    .any(|tab| matches!(tab.owner, TabOwner::Worker(_)))
            {
                return Err("浏览器正在使用中，无法清除登录资料；请等待任务结束后重试".to_string());
            }
        }
        let lock = launch_lock(&self.inner, InstanceKind::Worker);
        let _guard = lock.lock().await;
        let instance = self
            .inner
            .state
            .lock()
            .expect("host state")
            .instances
            .remove(&InstanceKind::Worker);
        if let Some(instance) = instance {
            stop_instance(instance).await;
        }
        let runtime = self.inner.data_dir.join("runtime");
        if let Ok(entries) = std::fs::read_dir(&runtime) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if is_worker_profile_artifact(&name) {
                    let path = entry.path();
                    let result = if path.is_dir() {
                        std::fs::remove_dir_all(&path)
                    } else {
                        std::fs::remove_file(&path)
                    };
                    if let Err(error) = result {
                        return Err(format!("remove worker browser data: {error}"));
                    }
                }
            }
        }
        info!("cleared Xgrass worker browser profile");
        Ok(())
    }

    /// Close every browser instance gracefully, waiting for Chrome/Edge to
    /// flush profile state. Used at process exit.
    pub async fn shutdown_async(&self) {
        if self.inner.shutting_down.swap(true, Ordering::SeqCst) {
            return;
        }
        self.invalidate_run_generation();
        revoke_all(&self.inner).await;
    }

    pub(crate) async fn release_task_now(&self, task_id: i64) {
        release_worker_task(&self.inner, task_id).await;
    }

    pub(crate) fn release_task(&self, task_id: i64) {
        let inner = self.inner.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                release_worker_task(&inner, task_id).await;
            });
        }
    }
}

impl AppBrowserHost for BrowserHost {
    fn list_tabs<'a>(
        &'a self,
        _app_key: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Value, AppError>> + Send + 'a>> {
        Box::pin(async move {
            let inner = &self.inner;
            check_instances_health(inner)?;
            let tabs: Vec<TabRecord> = {
                let state = inner.state.lock().expect("host state");
                let mut tabs: Vec<_> = state
                    .tabs
                    .values()
                    .collect::<Vec<_>>()
                    .into_iter()
                    .map(|tab| TabRecord {
                        id: tab.id.clone(),
                        owner: tab.owner,
                        controller: tab.controller,
                        instance: tab.instance,
                        context_id: tab.context_id.clone(),
                        target_id: tab.target_id.clone(),
                        session_id: tab.session_id.clone(),
                        url: tab.url.clone(),
                        title: tab.title.clone(),
                        doc_version: tab.doc_version,
                        refs: HashMap::new(),
                        last_ref_seq: 0,
                    })
                    .collect();
                tabs.sort_by(|a, b| a.id.cmp(&b.id));
                tabs
            };
            let mut list = Vec::new();
            for tab in tabs {
                list.push(tab.json());
            }
            Ok(json!({ "tabs": list }))
        })
    }

    fn create_tab<'a>(
        &'a self,
        _app_key: &'a str,
        body: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, AppError>> + Send + 'a>> {
        Box::pin(async move {
            let url = body
                .get("url")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|url| !url.is_empty())
                .map(str::to_string);
            if let Some(url) = &url {
                validate_navigation_url(url, None)?;
            }
            create_tab_inner(&self.inner, TabOwner::User, url).await
        })
    }

    fn delete_tab<'a>(
        &'a self,
        _app_key: &'a str,
        tab_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Value, AppError>> + Send + 'a>> {
        Box::pin(async move { delete_tab_inner(&self.inner, tab_id, None).await })
    }

    fn subscribe(
        &self,
        app_key: &str,
        outbound: BrowserStreamOutbound,
        options: BrowserStreamOptions,
    ) -> Result<mpsc::Sender<Value>, AppError> {
        let (tx, rx) = mpsc::channel::<Value>(32);
        let inner = self.inner.clone();
        let app_key = app_key.to_string();
        tokio::spawn(async move {
            subscription_loop(inner, app_key, outbound, rx, options).await;
        });
        Ok(tx)
    }

    fn close_app(&self, _app_key: &str) {
        // Bump the generation synchronously so old worker provider handles
        // fail immediately; cleanup and WS revocation follow asynchronously.
        self.invalidate_run_generation();
        let inner = self.inner.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                revoke_all(&inner).await;
            });
        }
    }

    fn shutdown(&self) {
        self.invalidate_run_generation();
        let inner = self.inner.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                revoke_all(&inner).await;
            });
        }
    }

    fn stream_capabilities(&self) -> Vec<String> {
        crate::browser_rtc::advertised_capabilities()
    }
}

// ---------------------------------------------------------------------------
// Paths and cleanup

fn cleanup_stale_files(runtime: &Path) {
    for name in [
        "browser-user.lock",
        "browser-worker.lock",
        "browser-user-profile/DevToolsActivePort",
        "browser-profile/DevToolsActivePort",
        "browser-worker-temp",
    ] {
        let path = runtime.join(name);
        if path.is_dir() {
            let _ = std::fs::remove_dir_all(&path);
        } else if path.exists() {
            let _ = std::fs::remove_file(&path);
        }
    }
}

fn is_worker_profile_artifact(name: &str) -> bool {
    name == "browser-profile"
        || name.starts_with("browser-profile.")
        || name == "browser-profile-live"
        || name == "browser-profile.tmp"
        || name == "browser-profile.old"
        || name == "browser-profile-worker"
        || name.starts_with("browser-profile-worker.")
        || name == "browser-worker-engine.json"
        || name == "browser-worker.lock"
        || name == "browser-worker-temp"
}

fn launch_lock(inner: &HostInner, kind: InstanceKind) -> Arc<AsyncMutex<()>> {
    inner
        .launch_locks
        .lock()
        .expect("launch locks")
        .entry(kind)
        .or_insert_with(|| Arc::new(AsyncMutex::new(())))
        .clone()
}

fn desired_config(
    data_dir: &Path,
    settings: &Settings,
    kind: InstanceKind,
) -> Result<InstanceConfig, AppError> {
    let resolution = resolve_browser_executable(Some(data_dir), settings.browser_executable_path());
    let Some(executable) = resolution.executable else {
        return Err(AppError::new(
            BROWSER_NOT_INSTALLED,
            resolution
                .reason
                .unwrap_or_else(|| "no supported local Chrome or Edge found".into()),
        ));
    };
    let (headless, _) = effective_headless(settings.browser_headless());
    let runtime = data_dir.join("runtime");
    let persist_login = settings.browser_persist_login();
    let (profile_dir, temp_profile) = match kind {
        InstanceKind::User => (runtime.join("browser-user-profile"), false),
        InstanceKind::Worker if persist_login => (runtime.join("browser-profile"), false),
        InstanceKind::Worker => (runtime.join("browser-worker-temp"), true),
    };
    Ok(InstanceConfig {
        headless,
        executable,
        persist_login,
        profile_dir,
        temp_profile,
    })
}

fn is_reparse_or_symlink(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

fn prepare_profile_dir(
    profile_dir: &Path,
    kind: InstanceKind,
    config: &InstanceConfig,
) -> Result<(), AppError> {
    let runtime = profile_dir
        .parent()
        .ok_or_else(|| AppError::new(BROWSER_START_TIMEOUT, "profile directory has no parent"))?;
    std::fs::create_dir_all(runtime)
        .map_err(|error| AppError::io("create browser runtime directory", error))?;
    if let Ok(meta) = std::fs::symlink_metadata(profile_dir) {
        if is_reparse_or_symlink(&meta) || !meta.file_type().is_dir() {
            return Err(AppError::new(
                codes::PATH_ESCAPE,
                "browser profile directory is not a real directory",
            ));
        }
    }
    if config.temp_profile {
        if profile_dir.exists() {
            std::fs::remove_dir_all(profile_dir)
                .map_err(|error| AppError::io("clear temporary browser profile", error))?;
        }
        std::fs::create_dir_all(profile_dir)
            .map_err(|error| AppError::io("create temporary browser profile", error))?;
    } else {
        std::fs::create_dir_all(profile_dir)
            .map_err(|error| AppError::io("create browser profile", error))?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(profile_dir, std::fs::Permissions::from_mode(0o700));
    }
    if kind == InstanceKind::Worker && config.persist_login {
        // Check worker profile compatibility: a legacy profile without our
        // engine marker (for example the old bundled Chromium) or a profile
        // last used by a different browser brand is preserved but not opened.
        let marker_path = runtime.join("browser-worker-engine.json");
        let marker_brand = std::fs::read_to_string(&marker_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|value| {
                value
                    .get("brand")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });
        let has_content = std::fs::read_dir(profile_dir)
            .map(|mut entries| entries.next().is_some())
            .unwrap_or(false);
        let incompatible = has_content
            && match &marker_brand {
                Some(brand) => brand != config.executable.brand,
                None => true,
            };
        if incompatible {
            let suffix = if marker_brand.is_some() {
                "incompatible"
            } else {
                "legacy"
            };
            let rotated = runtime.join(format!(
                "browser-profile.{suffix}-{}",
                uuid::Uuid::new_v4().simple()
            ));
            std::fs::rename(profile_dir, &rotated).map_err(|error| {
                AppError::new(
                    BROWSER_PROFILE_INCOMPATIBLE,
                    format!("cannot preserve incompatible worker browser profile: {error}"),
                )
            })?;
            std::fs::create_dir_all(profile_dir)
                .map_err(|error| AppError::io("create browser profile", error))?;
            let _ = std::fs::remove_file(&marker_path);
            warn!(
                profile = %rotated.display(),
                "preserved incompatible worker browser profile; a fresh profile requires signing in again"
            );
        }
    }
    // Never leave stale port files from a previous run.
    let _ = std::fs::remove_file(profile_dir.join("DevToolsActivePort"));
    Ok(())
}

/// Windows `canonicalize` prefixes `\\?\`; Chromium accepts a normal path.
fn spawn_executable_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let raw = path.to_string_lossy();
        if let Some(rest) = raw.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

fn acquire_lock(lock_path: &Path) -> Result<(), AppError> {
    use std::io::Write;
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(lock_path)
    {
        Ok(mut file) => {
            let _ = writeln!(file, "{}", std::process::id());
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Err(AppError::new(
            BROWSER_BUSY,
            "browser instance is already starting or running",
        )),
        Err(error) => Err(AppError::io("create browser lock file", error)),
    }
}

// ---------------------------------------------------------------------------
// Launch / stop

async fn ensure_instance(
    inner: &Arc<HostInner>,
    kind: InstanceKind,
) -> Result<Arc<Instance>, AppError> {
    let settings = inner.settings.read().expect("settings lock").clone();
    let desired = desired_config(&inner.data_dir, &settings, kind)?;
    let lock = launch_lock(inner, kind);
    let _guard = lock.lock().await;
    let existing = inner
        .state
        .lock()
        .expect("host state")
        .instances
        .get(&kind)
        .cloned();
    if let Some(instance) = existing {
        if instance.cdp.is_closed() {
            remove_instance_and_tabs(inner, kind);
            return Err(AppError::new(
                BROWSER_EXITED,
                "browser process exited or crashed; try again to restart it",
            ));
        }
        if !instance.config.same_launch(&desired) {
            return Err(AppError::new(
                BROWSER_RESTART_REQUIRED,
                "browser path, headless mode or persistence changed while tabs are open; restart Xgrass or close Browser to apply",
            ));
        }
        return Ok(instance);
    }
    let instance = launch_instance(inner, kind, desired).await?;
    Ok(instance)
}

async fn launch_instance(
    inner: &Arc<HostInner>,
    kind: InstanceKind,
    config: InstanceConfig,
) -> Result<Arc<Instance>, AppError> {
    let launch_started = Instant::now();
    prepare_profile_dir(&config.profile_dir, kind, &config)?;
    let runtime = inner.data_dir.join("runtime");
    let lock_path = runtime.join(format!("browser-{}.lock", kind.as_str()));
    let _ = std::fs::remove_file(&lock_path);
    acquire_lock(&lock_path)?;
    let cleanup_failed = |temp: bool, profile: &Path, lock: &Path| {
        let _ = std::fs::remove_file(lock);
        if temp {
            let _ = std::fs::remove_dir_all(profile);
        }
    };
    let mut args = vec![
        "--remote-debugging-address=127.0.0.1".to_string(),
        "--remote-debugging-port=0".to_string(),
        "--remote-allow-origins=*".to_string(),
        format!("--user-data-dir={}", config.profile_dir.display()),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        "--disable-background-networking".to_string(),
        "--disable-component-update".to_string(),
        "--disable-sync".to_string(),
        "--disable-hang-monitor".to_string(),
        "--mute-audio".to_string(),
    ];
    if config.headless {
        // Headless must not open an extra OS window; headed mode keeps the
        // real window so the canvas and the native window stay in sync.
        args.push("--headless=new".to_string());
        args.push("--no-startup-window".to_string());
        args.push("--hide-scrollbars".to_string());
    }
    let executable = spawn_executable_path(&config.executable.path);
    let launch_log = runtime.join(format!("browser-{}-launch.log", kind.as_str()));
    let _ = std::fs::remove_file(&launch_log);
    let launch_stderr = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&launch_log)
        .ok()
        .and_then(|file| file.try_clone().ok());
    let mut wrap = process_wrap::tokio::CommandWrap::with_new(&executable, |command| {
        command
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(launch_stderr.map(Stdio::from).unwrap_or_else(Stdio::null));
    });
    #[cfg(unix)]
    {
        use process_wrap::tokio::{KillOnDrop, ProcessGroup};
        wrap.wrap(ProcessGroup::leader());
        wrap.wrap(KillOnDrop);
    }
    #[cfg(windows)]
    {
        use process_wrap::tokio::{JobObject, KillOnDrop};
        wrap.wrap(JobObject);
        wrap.wrap(KillOnDrop);
    }
    let child = match wrap.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = std::fs::remove_file(&launch_log);
            cleanup_failed(config.temp_profile, &config.profile_dir, &lock_path);
            return Err(AppError::new(
                BROWSER_START_TIMEOUT,
                format!("could not start browser process: {error}"),
            ));
        }
    };
    let pid = child.id().unwrap_or_default();
    let mut child = child;
    let port_file = config.profile_dir.join("DevToolsActivePort");
    let deadline = Instant::now() + START_TIMEOUT;
    let mut ws_url: Option<String> = None;
    let mut exited_status: Option<String> = None;
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            exited_status = Some(status.to_string());
            break;
        }
        if let Ok(raw) = std::fs::read_to_string(&port_file) {
            let mut lines = raw.lines().map(str::trim).filter(|line| !line.is_empty());
            if let (Some(port_line), Some(path_line)) = (lines.next(), lines.next()) {
                if let Ok(port) = port_line.parse::<u16>() {
                    if port != 0
                        && path_line.starts_with("/devtools/browser/")
                        && !path_line.contains(char::is_whitespace)
                    {
                        ws_url = Some(format!("ws://127.0.0.1:{port}{path_line}"));
                        break;
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let Some(url) = ws_url else {
        let _ = child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
        drop(child);
        let stderr_tail = std::fs::read(&launch_log)
            .ok()
            .map(|bytes| {
                let start = bytes.len().saturating_sub(4096);
                String::from_utf8_lossy(&bytes[start..]).trim().to_string()
            })
            .unwrap_or_default();
        let _ = std::fs::remove_file(&launch_log);
        cleanup_failed(config.temp_profile, &config.profile_dir, &lock_path);
        if let Some(status) = exited_status {
            if let Some((code, message)) =
                browser_launch_error_for_stderr(&status.to_string(), &stderr_tail)
            {
                return Err(AppError::new(code, message));
            }
            let detail = if stderr_tail.is_empty() {
                String::new()
            } else {
                format!(": {stderr_tail}")
            };
            return Err(AppError::new(
                BROWSER_EXITED,
                format!("browser exited before it was ready ({status}){detail}; check the executable path and profile"),
            ));
        }
        let detail = if stderr_tail.is_empty() {
            String::new()
        } else {
            format!(": {stderr_tail}")
        };
        return Err(AppError::new(
            BROWSER_START_TIMEOUT,
            format!("browser did not expose a loopback DevTools endpoint in time{detail}; check the engine path or retry"),
        ));
    };
    let _ = std::fs::remove_file(&launch_log);
    let cdp = match Cdp::connect(kind, &url, inner.cdp_events.clone()).await {
        Ok(cdp) => cdp,
        Err(error) => {
            let _ = child.start_kill();
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            drop(child);
            cleanup_failed(config.temp_profile, &config.profile_dir, &lock_path);
            return Err(AppError::new(
                BROWSER_START_TIMEOUT,
                format!(
                    "could not connect to browser DevTools endpoint: {}",
                    error.message
                ),
            ));
        }
    };
    // Remember the engine brand for persistent worker profile compatibility.
    if kind == InstanceKind::Worker && config.persist_login {
        let marker = inner
            .data_dir
            .join("runtime")
            .join("browser-worker-engine.json");
        let _ = std::fs::write(
            marker,
            serde_json::to_vec(&json!({
                "formatVersion": 1,
                "brand": config.executable.brand,
                "channel": config.executable.channel,
            }))
            .unwrap_or_default(),
        );
    }
    // Discover target info changes for titles and navigation events.
    let _ = cdp
        .call(
            None,
            "Target.setDiscoverTargets",
            json!({ "discover": true }),
        )
        .await;
    let instance = Arc::new(Instance {
        kind,
        config: config.clone(),
        cdp,
        child: AsyncMutex::new(Some(child)),
        pid,
        lock_path,
        profile_dir: config.profile_dir.clone(),
        temp_profile: config.temp_profile,
        stopping: AtomicBool::new(false),
    });
    inner
        .state
        .lock()
        .expect("host state")
        .instances
        .insert(kind, instance.clone());
    info!(
        instance = kind.as_str(),
        pid,
        brand = config.executable.brand,
        startup_ms = launch_started.elapsed().as_millis() as u64,
        "browser instance started"
    );
    Ok(instance)
}

async fn stop_instance(instance: Arc<Instance>) {
    if instance.stopping.swap(true, Ordering::SeqCst) {
        return;
    }
    if !instance.cdp.is_closed() {
        let _ = tokio::time::timeout(
            Duration::from_secs(4),
            instance.cdp.call(None, "Browser.close", json!({})),
        )
        .await;
    }
    let mut child_slot = instance.child.lock().await;
    if let Some(mut child) = child_slot.take() {
        let deadline = Instant::now() + STOP_TIMEOUT;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                _ => {}
            }
            if Instant::now() >= deadline {
                let _ = child.start_kill();
                let _ = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;
                break;
            }
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
    }
    drop(child_slot);
    let _ = std::fs::remove_file(&instance.lock_path);
    let _ = std::fs::remove_file(instance.profile_dir.join("DevToolsActivePort"));
    if instance.temp_profile && instance.profile_dir.exists() {
        let _ = std::fs::remove_dir_all(&instance.profile_dir);
    }
    info!(
        instance = instance.kind.as_str(),
        pid = instance.pid,
        "browser instance stopped"
    );
}

fn remove_instance_and_tabs(inner: &Arc<HostInner>, kind: InstanceKind) {
    let removed_instance;
    let closed_tabs;
    {
        let mut state = inner.state.lock().expect("host state");
        removed_instance = state.instances.remove(&kind);
        let ids: Vec<String> = state
            .tabs
            .iter()
            .filter(|(_, tab)| tab.instance == kind)
            .map(|(id, _)| id.clone())
            .collect();
        closed_tabs = ids.clone();
        for id in &ids {
            state.tabs.remove(id);
        }
        if kind == InstanceKind::Worker {
            for task in state.worker_tasks.values_mut() {
                task.context_id = None;
            }
        }
    }
    if let Some(instance) = removed_instance {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move { stop_instance(instance).await });
        }
    }
    for id in closed_tabs {
        let _ = inner.host_events.send(HostEvent::TabClosed(id));
    }
    let _ = inner.host_events.send(HostEvent::TabsChanged);
}

fn check_instances_health(inner: &Arc<HostInner>) -> Result<(), AppError> {
    let crashed: Vec<InstanceKind> = {
        let state = inner.state.lock().expect("host state");
        state
            .instances
            .iter()
            .filter(|(_, instance)| instance.cdp.is_closed())
            .map(|(kind, _)| *kind)
            .collect()
    };
    if crashed.is_empty() {
        return Ok(());
    }
    for kind in crashed {
        remove_instance_and_tabs(inner, kind);
    }
    Err(AppError::new(
        BROWSER_EXITED,
        "browser process exited; its tabs are invalid. Start again from the Browser UI or worker tool.",
    ))
}

// ---------------------------------------------------------------------------
// Tabs

pub(crate) fn validate_navigation_url(
    raw: &str,
    own_cdp_port: Option<u16>,
) -> Result<String, AppError> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 4096 || raw.chars().any(|ch| ch.is_control()) {
        return Err(AppError::new(codes::VALIDATION, "invalid navigation URL"));
    }
    let parsed = reqwest::Url::parse(raw).map_err(|_| {
        AppError::new(
            codes::VALIDATION,
            "navigation URL is not a valid absolute URL",
        )
    })?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(AppError::new(
            codes::VALIDATION,
            "only http(s) navigation is allowed; local files, scripts and browser-internal URLs are rejected",
        ));
    }
    if let Some(port) = own_cdp_port {
        let host = parsed.host_str().unwrap_or_default();
        if parsed.port() == Some(port) && matches!(host, "127.0.0.1" | "localhost" | "[::1]") {
            return Err(AppError::new(
                codes::VALIDATION,
                "navigation to the browser debugging endpoint is rejected",
            ));
        }
    }
    Ok(parsed.to_string())
}

async fn resolve_task_context(
    inner: &Arc<HostInner>,
    instance: &Instance,
    task_id: i64,
) -> Result<Option<String>, AppError> {
    let persist = inner
        .settings
        .read()
        .expect("settings lock")
        .browser_persist_login();
    if persist {
        return Ok(None);
    }
    let existing = inner
        .state
        .lock()
        .expect("host state")
        .worker_tasks
        .get(&task_id)
        .and_then(|task| task.context_id.clone());
    if let Some(id) = existing {
        return Ok(Some(id));
    }
    let result = instance
        .cdp
        .call(
            None,
            "Target.createBrowserContext",
            json!({ "disposeOnDetach": false }),
        )
        .await
        .map_err(|error| {
            AppError::new(
                codes::SERVICE_FAILED,
                format!("create browser context: {}", error.message),
            )
        })?;
    let context_id = result
        .get("browserContextId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| AppError::new(codes::SERVICE_FAILED, "browser returned no context id"))?;
    let existing_or_missing = {
        let mut state = inner.state.lock().expect("host state");
        let Some(task) = state.worker_tasks.get_mut(&task_id) else {
            return Err(AppError::new(
                codes::TAB_NOT_FOUND,
                "task ended before the browser context could be created",
            ));
        };
        if let Some(existing) = &task.context_id {
            Some(existing.clone())
        } else {
            task.context_id = Some(context_id.clone());
            None
        }
    };
    if existing_or_missing.is_some() {
        let _ = instance
            .cdp
            .call(
                None,
                "Target.disposeBrowserContext",
                json!({ "browserContextId": context_id }),
            )
            .await;
    }
    Ok(Some(existing_or_missing.unwrap_or(context_id)))
}

pub(crate) async fn create_tab_inner(
    inner: &Arc<HostInner>,
    owner: TabOwner,
    initial_url: Option<String>,
) -> Result<Value, AppError> {
    check_instances_health(inner)?;
    let url = initial_url.unwrap_or_else(|| "about:blank".to_string());
    if url != "about:blank" {
        let port = inner
            .state
            .lock()
            .expect("host state")
            .instances
            .values()
            .next()
            .map(|instance| instance.cdp.port());
        validate_navigation_url(&url, port)?;
    }
    let kind = match owner {
        TabOwner::User => InstanceKind::User,
        TabOwner::Worker(_) => InstanceKind::Worker,
    };
    let mut reserved = false;
    if let TabOwner::Worker(task_id) = owner {
        let mut state = inner.state.lock().expect("host state");
        if !state.worker_tasks.contains_key(&task_id) {
            if state.worker_tasks.len() >= MAX_LIVE_BROWSERS {
                return Err(AppError::new(
                    BROWSER_BUSY,
                    format!(
                        "browser concurrency limit reached ({MAX_LIVE_BROWSERS}); retry after another worker task finishes"
                    ),
                ));
            }
            state
                .worker_tasks
                .insert(task_id, WorkerTaskState { context_id: None });
            reserved = true;
        }
    }
    let instance = match ensure_instance(inner, kind).await {
        Ok(instance) => instance,
        Err(error) => {
            if reserved {
                if let TabOwner::Worker(task_id) = owner {
                    inner
                        .state
                        .lock()
                        .expect("host state")
                        .worker_tasks
                        .remove(&task_id);
                }
            }
            return Err(error);
        }
    };
    let context_id = match (owner, kind) {
        (TabOwner::Worker(task_id), InstanceKind::Worker) => {
            match resolve_task_context(inner, &instance, task_id).await {
                Ok(context) => context,
                Err(error) => {
                    if reserved {
                        if let TabOwner::Worker(task_id) = owner {
                            inner
                                .state
                                .lock()
                                .expect("host state")
                                .worker_tasks
                                .remove(&task_id);
                        }
                    }
                    return Err(error);
                }
            }
        }
        _ => None,
    };
    let mut create_params = json!({ "url": url });
    if let Some(context) = &context_id {
        create_params["browserContextId"] = json!(context);
    }
    let created = match instance
        .cdp
        .call(None, "Target.createTarget", create_params)
        .await
    {
        Ok(created) => created,
        Err(error) => {
            if reserved {
                if let TabOwner::Worker(task_id) = owner {
                    inner
                        .state
                        .lock()
                        .expect("host state")
                        .worker_tasks
                        .remove(&task_id);
                }
            }
            return Err(AppError::new(
                codes::SERVICE_FAILED,
                format!("create browser tab: {}", error.message),
            ));
        }
    };
    let target_id = created
        .get("targetId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| AppError::new(codes::SERVICE_FAILED, "browser returned no target id"))?;
    let attached = match instance
        .cdp
        .call(
            None,
            "Target.attachToTarget",
            json!({ "targetId": target_id, "flatten": true }),
        )
        .await
    {
        Ok(attached) => attached,
        Err(error) => {
            let _ = instance
                .cdp
                .call(None, "Target.closeTarget", json!({ "targetId": target_id }))
                .await;
            return Err(AppError::new(
                codes::SERVICE_FAILED,
                format!("attach browser tab: {}", error.message),
            ));
        }
    };
    let session_id = attached
        .get("sessionId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| AppError::new(codes::SERVICE_FAILED, "browser returned no session id"))?;
    let _ = instance
        .cdp
        .call(Some(&session_id), "Page.enable", json!({}))
        .await;
    let tab_id = format!("tab-{}", uuid::Uuid::new_v4().simple());
    let controller = match owner {
        TabOwner::User => TabController::User,
        TabOwner::Worker(_) => TabController::Agent,
    };
    let tab = TabRecord {
        id: tab_id.clone(),
        owner,
        controller,
        instance: kind,
        context_id,
        target_id,
        session_id,
        url: url.clone(),
        title: String::new(),
        doc_version: 1,
        refs: HashMap::new(),
        last_ref_seq: 0,
    };
    let released = {
        let state = inner.state.lock().expect("host state");
        match owner {
            TabOwner::Worker(task_id) => !state.worker_tasks.contains_key(&task_id),
            TabOwner::User => false,
        }
    };
    if released {
        let _ = instance
            .cdp
            .call(
                None,
                "Target.closeTarget",
                json!({ "targetId": tab.target_id }),
            )
            .await;
        return Err(AppError::new(
            codes::TAB_NOT_FOUND,
            "task ended before the browser tab could be registered",
        ));
    }
    {
        let mut state = inner.state.lock().expect("host state");
        state.tabs.insert(tab_id.clone(), tab);
    }
    let _ = inner.host_events.send(HostEvent::TabsChanged);
    Ok(json!({
        "id": tab_id,
        "owner": owner.as_str(),
        "controller": controller.as_str(),
        "taskId": owner.task_id(),
        "title": "",
        "url": url,
        "active": false,
    }))
}

pub(crate) async fn delete_tab_inner(
    inner: &Arc<HostInner>,
    tab_id: &str,
    required_owner: Option<TabOwner>,
) -> Result<Value, AppError> {
    let (tab, instance) = {
        let mut state = inner.state.lock().expect("host state");
        let Some(tab) = state.tabs.get(tab_id) else {
            return Err(AppError::new(codes::TAB_NOT_FOUND, "browser tab not found"));
        };
        if let Some(required) = required_owner {
            if tab.owner != required {
                return Err(AppError::new(codes::TAB_NOT_FOUND, "browser tab not found"));
            }
        }
        let tab = state.tabs.remove(tab_id).expect("tab checked");
        let instance = state.instances.get(&tab.instance).cloned();
        (tab, instance)
    };
    if let Some(instance) = instance {
        let _ = instance
            .cdp
            .call(
                None,
                "Target.closeTarget",
                json!({ "targetId": tab.target_id }),
            )
            .await;
    }
    let _ = inner.host_events.send(HostEvent::TabClosed(tab.id.clone()));
    let _ = inner.host_events.send(HostEvent::TabsChanged);
    cleanup_idle_instance(inner, tab.instance).await;
    Ok(json!({ "closed": true, "id": tab.id }))
}

async fn cleanup_idle_instance(inner: &Arc<HostInner>, kind: InstanceKind) {
    let to_stop = {
        let mut state = inner.state.lock().expect("host state");
        let has_tabs = state.tabs.values().any(|tab| tab.instance == kind);
        let stop = match kind {
            InstanceKind::User => !has_tabs,
            InstanceKind::Worker => state.worker_tasks.is_empty() && !has_tabs,
        };
        if stop {
            let instance = state.instances.remove(&kind);
            if kind == InstanceKind::Worker {
                for task in state.worker_tasks.values_mut() {
                    task.context_id = None;
                }
            }
            instance
        } else {
            None
        }
    };
    if let Some(instance) = to_stop {
        stop_instance(instance).await;
    }
}

pub(crate) async fn release_worker_task(inner: &Arc<HostInner>, task_id: i64) {
    fail_pending_for(inner, task_id);
    let removed_tabs;
    let context;
    let instance;
    {
        let mut state = inner.state.lock().expect("host state");
        state.worker_tasks.remove(&task_id);
        inner
            .consent
            .lock()
            .expect("consent lock")
            .retain(|(id, _), _| *id != task_id);
        let ids: Vec<String> = state
            .tabs
            .iter()
            .filter(|(_, tab)| tab.owner == TabOwner::Worker(task_id))
            .map(|(id, _)| id.clone())
            .collect();
        removed_tabs = ids
            .iter()
            .filter_map(|id| state.tabs.remove(id))
            .collect::<Vec<_>>();
        context = removed_tabs.iter().find_map(|tab| tab.context_id.clone());
        instance = state.instances.get(&InstanceKind::Worker).cloned();
    }
    if let Some(instance) = instance {
        for tab in &removed_tabs {
            let _ = instance
                .cdp
                .call(
                    None,
                    "Target.closeTarget",
                    json!({ "targetId": tab.target_id }),
                )
                .await;
        }
        if let Some(context_id) = context {
            let _ = instance
                .cdp
                .call(
                    None,
                    "Target.disposeBrowserContext",
                    json!({ "browserContextId": context_id }),
                )
                .await;
        }
    }
    for tab in removed_tabs {
        let _ = inner.host_events.send(HostEvent::TabClosed(tab.id));
    }
    let _ = inner.host_events.send(HostEvent::TabsChanged);
    cleanup_idle_instance(inner, InstanceKind::Worker).await;
}

async fn release_all_worker(inner: &Arc<HostInner>) {
    let tasks: Vec<i64> = inner
        .state
        .lock()
        .expect("host state")
        .worker_tasks
        .keys()
        .copied()
        .collect();
    for task_id in tasks {
        release_worker_task(inner, task_id).await;
    }
    // Also close any orphan worker tabs without a task row.
    let orphan_tabs: Vec<String> = inner
        .state
        .lock()
        .expect("host state")
        .tabs
        .iter()
        .filter(|(_, tab)| tab.instance == InstanceKind::Worker)
        .map(|(id, _)| id.clone())
        .collect();
    for tab_id in orphan_tabs {
        let _ = delete_tab_inner(inner, &tab_id, None).await;
    }
    cleanup_idle_instance(inner, InstanceKind::Worker).await;
}

async fn revoke_all(inner: &Arc<HostInner>) {
    let (tabs, instances) = {
        let mut state = inner.state.lock().expect("host state");
        state.app_generation = state.app_generation.wrapping_add(1).max(1);
        state.tabs.clear();
        state.worker_tasks.clear();
        inner.consent.lock().expect("consent lock").clear();
        let tabs: Vec<TabRecord> = Vec::new();
        let instances: Vec<Arc<Instance>> = state.instances.drain().map(|(_, i)| i).collect();
        (tabs, instances)
    };
    let _ = tabs;
    let _ = inner.host_events.send(HostEvent::Revoked);
    fail_all_pending(inner);
    for instance in instances {
        drop(instance.cdp.clone());
        stop_instance(instance).await;
    }
}

// ---------------------------------------------------------------------------
// Global CDP events (titles, URLs, navigation invalidation)

async fn global_event_loop(inner: Arc<HostInner>) {
    let mut rx = inner.cdp_events.subscribe();
    // Event-first: targetInfoChanged/frameNavigated update immediately. The
    // low-frequency fallback batches one Target.getTargets per instance
    // instead of a per-tab Target.getTargetInfo every 350 ms, preserving
    // script-driven document.title updates.
    let mut ticker = tokio::time::interval(Duration::from_secs(1));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            event = rx.recv() => match event {
                Ok(event) => handle_global_event(&inner, event).await,
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            },
            _ = ticker.tick() => refresh_tab_targets(&inner).await,
        }
    }
}

fn apply_target_snapshot(
    inner: &Arc<HostInner>,
    tab_id: &str,
    target_id: &str,
    title: &str,
    url: &str,
) {
    let changed = {
        let mut state = inner.state.lock().expect("host state");
        let Some(tab) = state.tabs.get_mut(tab_id) else {
            return;
        };
        if tab.target_id != target_id {
            return;
        }
        let mut changed = false;
        if tab.title != title {
            tab.title = title.to_string();
            changed = true;
        }
        if !url.is_empty() && tab.url != url {
            tab.url = url.to_string();
            tab.doc_version = tab.doc_version.wrapping_add(1);
            tab.refs.clear();
            changed = true;
        }
        changed
    };
    if changed {
        let _ = inner
            .host_events
            .send(HostEvent::TabUpdated(tab_id.to_string()));
    }
}

/// Poll `Target.getTargets` once per running instance. Chrome/Edge do not emit
/// `targetInfoChanged` for script-driven `document.title` changes and title
/// updates are useful both to the host UI and worker snapshots.
async fn refresh_tab_targets(inner: &Arc<HostInner>) {
    let grouped: Vec<(Arc<Instance>, Vec<(String, String)>)> = {
        let state = inner.state.lock().expect("host state");
        let mut by_instance: HashMap<InstanceKind, (Arc<Instance>, Vec<(String, String)>)> =
            HashMap::new();
        for (id, tab) in state.tabs.iter() {
            let Some(instance) = state.instances.get(&tab.instance).cloned() else {
                continue;
            };
            by_instance
                .entry(tab.instance)
                .or_insert_with(|| (instance, Vec::new()))
                .1
                .push((id.clone(), tab.target_id.clone()));
        }
        by_instance.into_values().collect()
    };
    for (instance, tabs) in grouped {
        let Ok(value) = instance
            .cdp
            .call(None, "Target.getTargets", json!({}))
            .await
        else {
            continue;
        };
        let Some(infos) = value.get("targetInfos").and_then(Value::as_array) else {
            continue;
        };
        for (tab_id, target_id) in tabs {
            let Some(target) = infos.iter().find(|info| {
                info.get("targetId").and_then(Value::as_str) == Some(target_id.as_str())
            }) else {
                continue;
            };
            let url = target
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let title = target
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default();
            apply_target_snapshot(inner, &tab_id, &target_id, title, url);
        }
    }
}

async fn handle_global_event(inner: &Arc<HostInner>, event: CdpEvent) {
    match event.method.as_str() {
        "Target.targetInfoChanged" => {
            let Some(info) = event.params.get("targetInfo") else {
                return;
            };
            let target_id = info
                .get("targetId")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let url = info.get("url").and_then(Value::as_str).unwrap_or_default();
            let title = info
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let changed = {
                let mut state = inner.state.lock().expect("host state");
                let Some(tab) = state
                    .tabs
                    .values_mut()
                    .find(|tab| tab.instance == event.instance && tab.target_id == target_id)
                else {
                    return;
                };
                let mut changed = false;
                if tab.title != title {
                    tab.title = title.to_string();
                    changed = true;
                }
                if !url.is_empty() && tab.url != url {
                    tab.url = url.to_string();
                    tab.doc_version = tab.doc_version.wrapping_add(1);
                    tab.refs.clear();
                    changed = true;
                }
                if changed {
                    Some(tab.id.clone())
                } else {
                    None
                }
            };
            if let Some(id) = changed {
                let _ = inner.host_events.send(HostEvent::TabUpdated(id));
            }
        }
        "Page.frameNavigated" => {
            let Some(frame) = event.params.get("frame") else {
                return;
            };
            if frame.get("parentId").and_then(Value::as_str).is_some() {
                return; // subframe
            }
            let url = frame.get("url").and_then(Value::as_str).unwrap_or_default();
            let session = event.session_id.as_deref().unwrap_or_default();
            let changed = {
                let mut state = inner.state.lock().expect("host state");
                let Some(tab) = state
                    .tabs
                    .values_mut()
                    .find(|tab| tab.instance == event.instance && tab.session_id == session)
                else {
                    return;
                };
                tab.url = url.to_string();
                tab.doc_version = tab.doc_version.wrapping_add(1);
                tab.refs.clear();
                tab.id.clone()
            };
            let _ = inner.host_events.send(HostEvent::TabUpdated(changed));
        }
        "Target.targetDestroyed" => {
            let target_id = event
                .params
                .get("targetId")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let removed = {
                let mut state = inner.state.lock().expect("host state");
                let id = state
                    .tabs
                    .iter()
                    .find(|(_, tab)| tab.instance == event.instance && tab.target_id == target_id)
                    .map(|(id, _)| id.clone());
                id.and_then(|id| state.tabs.remove(&id))
            };
            if let Some(tab) = removed {
                let _ = inner.host_events.send(HostEvent::TabClosed(tab.id));
                let _ = inner.host_events.send(HostEvent::TabsChanged);
                if tab.instance == InstanceKind::User {
                    // User closed the tab from the real window (headed mode).
                    let should_stop = {
                        let mut state = inner.state.lock().expect("host state");
                        if state
                            .tabs
                            .values()
                            .any(|tab| tab.instance == InstanceKind::User)
                        {
                            None
                        } else {
                            state.instances.remove(&InstanceKind::User)
                        }
                    };
                    if let Some(instance) = should_stop {
                        tokio::spawn(async move { stop_instance(instance).await });
                    }
                }
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Consent for worker origin access

pub(crate) fn origin_of(url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(url.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?;
    if host.is_empty() {
        return None;
    }
    Some(match parsed.port() {
        Some(port) => format!("{}://{host}:{port}", parsed.scheme()),
        None => format!("{}://{host}", parsed.scheme()),
    })
}

fn fail_pending_for(inner: &Arc<HostInner>, task_id: i64) {
    let request_id = inner.pending.lock().expect("pending lock").remove(&task_id);
    let Some(request_id) = request_id else {
        return;
    };
    if let Some(sender) = inner
        .approvals
        .lock()
        .expect("approvals lock")
        .remove(&request_id)
    {
        let _ = sender.send(ApprovalDecision::Deny);
    }
    let _ = inner.events.send(ChatEvent::ApprovalDismiss { request_id });
}

fn fail_all_pending(inner: &Arc<HostInner>) {
    let ids: Vec<i64> = inner
        .pending
        .lock()
        .expect("pending lock")
        .keys()
        .copied()
        .collect();
    for id in ids {
        fail_pending_for(inner, id);
    }
}

fn clear_pending(inner: &Arc<HostInner>, task_id: i64, request_id: &str) {
    let mut pending = inner.pending.lock().expect("pending lock");
    if pending
        .get(&task_id)
        .is_some_and(|current| current == request_id)
    {
        pending.remove(&task_id);
    }
}

pub(crate) async fn ensure_origin_consent(
    inner: &Arc<HostInner>,
    task_id: i64,
    task_name: &str,
    origin: &str,
    cancel: Option<&tokio_util::sync::CancellationToken>,
) -> Result<(), ToolOutcome> {
    let (policy_always, persisted) = {
        let settings = inner.settings.read().expect("settings lock");
        (
            settings.browser_auto_approve_name() == "always",
            settings
                .browser_always_allow_origins
                .iter()
                .any(|allowed| allowed == origin),
        )
    };
    if policy_always || persisted {
        return Ok(());
    }
    if let Some(allowed) = inner
        .consent
        .lock()
        .expect("consent lock")
        .get(&(task_id, origin.to_string()))
        .copied()
    {
        return if allowed {
            Ok(())
        } else {
            Err(ToolOutcome::failure(
                "browser",
                "USER_DENIED",
                format!("The user declined browser access to {origin} for this task. Do not retry; report the blocked step."),
            ))
        };
    }
    let request_id = uuid::Uuid::new_v4().to_string();
    let (tx, rx) = oneshot::channel();
    inner
        .approvals
        .lock()
        .expect("approvals lock")
        .insert(request_id.clone(), tx);
    inner
        .pending
        .lock()
        .expect("pending lock")
        .insert(task_id, request_id.clone());
    let _ = inner.events.send(ChatEvent::ApprovalAsk {
        request_id: request_id.clone(),
        tool_name: "浏览器".into(),
        permissions: origin.to_string(),
        justification: format!("任务「{task_name}」请求访问 {origin}。"),
        command: None,
        rememberable: true,
    });
    let decision = {
        let wait = async {
            tokio::select! {
                result = tokio::time::timeout(CONSENT_TIMEOUT, rx) => match result {
                    Ok(Ok(decision)) => decision,
                    _ => ApprovalDecision::Deny,
                },
                _ = async {
                    if let Some(token) = cancel {
                        token.cancelled().await;
                    } else {
                        std::future::pending::<()>().await;
                    }
                } => ApprovalDecision::Deny,
            }
        };
        wait.await
    };
    clear_pending(inner, task_id, &request_id);
    inner
        .approvals
        .lock()
        .expect("approvals lock")
        .remove(&request_id);
    match decision {
        ApprovalDecision::Deny => {
            inner
                .consent
                .lock()
                .expect("consent lock")
                .insert((task_id, origin.to_string()), false);
            Err(ToolOutcome::failure(
                "browser",
                "USER_DENIED",
                format!("The user declined browser access to {origin}. Do not retry; report the blocked step."),
            ))
        }
        ApprovalDecision::Allow => {
            inner
                .consent
                .lock()
                .expect("consent lock")
                .insert((task_id, origin.to_string()), true);
            Ok(())
        }
        ApprovalDecision::Always => {
            inner
                .consent
                .lock()
                .expect("consent lock")
                .insert((task_id, origin.to_string()), true);
            let mut settings = inner.settings.write().expect("settings lock");
            if !settings
                .browser_always_allow_origins
                .iter()
                .any(|allowed| allowed == origin)
            {
                settings
                    .browser_always_allow_origins
                    .push(origin.to_string());
                settings.browser_always_allow_origins.sort();
            }
            if let Err(error) = Settings::save(&inner.db, &settings) {
                warn!("browser: save always-allow origins failed: {error}");
            }
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// UI stream subscription

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QualityPreset {
    Smooth,
    Balanced,
    Sharp,
}

impl QualityPreset {
    fn jpeg_quality(self) -> u32 {
        match self {
            Self::Smooth => 50,
            Self::Balanced => 80,
            Self::Sharp => 92,
        }
    }

    fn every_nth_frame(self) -> u32 {
        match self {
            Self::Smooth => 2,
            Self::Balanced | Self::Sharp => 1,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Smooth => "smooth",
            Self::Balanced => "balanced",
            Self::Sharp => "sharp",
        }
    }
}

pub(crate) const BINARY_FRAME_VERSION: u8 = 1;
pub(crate) const BINARY_FRAME_MAX_HEADER: usize = 4096;
const MAX_FRAME_BYTES: usize = 1_000_000;
const FRAME_ACK_TIMEOUT: Duration = Duration::from_secs(2);
const RELAY_TARGET_BYTES_PER_SEC: f64 = 200_000.0;
const RELAY_BUCKET_CAPACITY: f64 = 250_000.0;
const RELAY_WINDOW: Duration = Duration::from_secs(5);
const RELAY_WINDOW_MAX_BYTES: usize = 1_250_000;
const DEFAULT_CAPTURE_MAX_WIDTH: u32 = 1280;
const DEFAULT_CAPTURE_MAX_HEIGHT: u32 = 720;

/// Versioned binary JPEG envelope: `[version=1][header_len: u32 BE][JSON header][JPEG]`.
pub(crate) fn encode_binary_frame(header: &Value, jpeg: &[u8]) -> Option<Vec<u8>> {
    let header_bytes = serde_json::to_vec(header).ok()?;
    if header_bytes.is_empty() || header_bytes.len() > BINARY_FRAME_MAX_HEADER {
        return None;
    }
    let total = 5 + header_bytes.len() + jpeg.len();
    if total > MAX_FRAME_BYTES {
        return None;
    }
    let mut out = Vec::with_capacity(total);
    out.push(BINARY_FRAME_VERSION);
    out.extend_from_slice(&(header_bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(&header_bytes);
    out.extend_from_slice(jpeg);
    Some(out)
}

fn base64_decoded_len(raw: &str) -> usize {
    let padding = raw
        .as_bytes()
        .iter()
        .rev()
        .take(2)
        .take_while(|byte| **byte == b'=')
        .count();
    (raw.len() / 4).saturating_mul(3).saturating_sub(padding)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CaptureProfile {
    max_width: u32,
    max_height: u32,
    jpeg_delta: i32,
    target_fps: u32,
}

const CAPTURE_PROFILES: [CaptureProfile; 4] = [
    CaptureProfile {
        max_width: DEFAULT_CAPTURE_MAX_WIDTH,
        max_height: DEFAULT_CAPTURE_MAX_HEIGHT,
        jpeg_delta: 0,
        target_fps: 20,
    },
    CaptureProfile {
        max_width: 960,
        max_height: 540,
        jpeg_delta: -12,
        target_fps: 15,
    },
    CaptureProfile {
        max_width: 960,
        max_height: 540,
        jpeg_delta: -24,
        target_fps: 12,
    },
    CaptureProfile {
        max_width: 640,
        max_height: 360,
        jpeg_delta: -24,
        target_fps: 8,
    },
];

fn capture_dimensions(
    width: f64,
    height: f64,
    dpr: f64,
    max_width: u32,
    max_height: u32,
) -> (u32, u32) {
    let raw_width = (width * dpr).max(1.0);
    let raw_height = (height * dpr).max(1.0);
    let scale = (max_width as f64 / raw_width)
        .min(max_height as f64 / raw_height)
        .min(1.0);
    (
        (raw_width * scale).round().max(1.0) as u32,
        (raw_height * scale).round().max(1.0) as u32,
    )
}

/// Classify Chromium launch stderr without treating every zygote crash as a
/// sandbox denial. Only explicit namespace/sandbox permission failures count.
fn is_browser_sandbox_failure(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("failed to move to new namespace")
        || lower.contains("no usable sandbox")
        || lower.contains("namespace sandbox")
    {
        return true;
    }
    let mentions_sandbox = lower.contains("sandbox");
    if mentions_sandbox
        && (lower.contains("fail")
            || lower.contains("permission")
            || lower.contains("not permitted")
            || lower.contains("no usable")
            || lower.contains("namespace")
            || lower.contains("cannot")
            || lower.contains("denied")
            || lower.contains("configured correctly")
            || lower.contains("suid"))
    {
        return true;
    }
    let mentions_zygote = lower.contains("zygote");
    mentions_zygote
        && (mentions_sandbox
            || lower.contains("namespace")
            || lower.contains("operation not permitted")
            || lower.contains("permission denied"))
}

fn browser_launch_error_for_stderr(
    status: &str,
    stderr_tail: &str,
) -> Option<(&'static str, String)> {
    if is_browser_sandbox_failure(stderr_tail) {
        return Some((
            BROWSER_SANDBOX_FAILED,
            format!(
                "{BROWSER_SANDBOX_FAILED}: browser sandbox initialization failed ({status}); check compose security_opt (seccomp/AppArmor), user namespaces or the setuid helper instead of disabling the sandbox: {stderr_tail}"
            ),
        ));
    }
    None
}

fn effective_jpeg_quality(quality: QualityPreset, profile: CaptureProfile) -> u32 {
    let base = quality.jpeg_quality() as i32;
    (base + profile.jpeg_delta).clamp(30, 92) as u32
}

#[derive(Debug)]
struct AdaptiveController {
    level: usize,
    last_change: Instant,
    good_since: Option<Instant>,
}

impl AdaptiveController {
    fn new(now: Instant) -> Self {
        Self {
            level: 0,
            last_change: now,
            good_since: None,
        }
    }

    fn profile(&self) -> CaptureProfile {
        CAPTURE_PROFILES[self.level.min(CAPTURE_PROFILES.len() - 1)]
    }

    /// Returns true when the capture profile changed (restart collection).
    fn note_pressure(&mut self, now: Instant) -> bool {
        self.good_since = None;
        if now.duration_since(self.last_change) < Duration::from_millis(700) {
            return false;
        }
        self.last_change = now;
        if self.level + 1 < CAPTURE_PROFILES.len() {
            self.level += 1;
            true
        } else {
            false
        }
    }

    /// Recover one step only after at least 5 seconds without pressure.
    fn note_ok(&mut self, now: Instant) -> bool {
        if self.level == 0 {
            return false;
        }
        let Some(since) = self.good_since else {
            self.good_since = Some(now);
            return false;
        };
        if now.duration_since(since) >= Duration::from_secs(5) {
            self.level -= 1;
            self.last_change = now;
            self.good_since = None;
            true
        } else {
            false
        }
    }
}

#[derive(Debug)]
enum BudgetDecision {
    Allow,
    Wait(Duration),
    TooLarge,
}

/// Relay media budget: target 1.6 Mbps (200 KB/s) with a 250 KB bucket and a
/// hard 5-second 1.25 MB window. Only preview payload bytes are charged; chat,
/// input and protocol control stay outside the media bucket.
#[derive(Debug)]
struct RelayBudget {
    tokens: f64,
    last_refill: Instant,
    window: VecDeque<(Instant, usize)>,
    window_bytes: usize,
}

impl RelayBudget {
    fn new(now: Instant) -> Self {
        Self {
            tokens: RELAY_BUCKET_CAPACITY,
            last_refill: now,
            window: VecDeque::new(),
            window_bytes: 0,
        }
    }

    fn prune(&mut self, now: Instant) {
        while let Some((at, bytes)) = self.window.front().copied() {
            if now.duration_since(at) >= RELAY_WINDOW {
                self.window.pop_front();
                self.window_bytes = self.window_bytes.saturating_sub(bytes);
            } else {
                break;
            }
        }
    }

    fn refill(&mut self, now: Instant) {
        let elapsed = now.duration_since(self.last_refill).as_secs_f64();
        self.last_refill = now;
        self.tokens =
            (self.tokens + elapsed * RELAY_TARGET_BYTES_PER_SEC).min(RELAY_BUCKET_CAPACITY);
    }

    fn try_charge(&mut self, bytes: usize, now: Instant) -> BudgetDecision {
        self.prune(now);
        self.refill(now);
        if bytes > RELAY_WINDOW_MAX_BYTES || bytes as f64 > RELAY_BUCKET_CAPACITY {
            return BudgetDecision::TooLarge;
        }
        if self.window_bytes + bytes > RELAY_WINDOW_MAX_BYTES {
            let wait = self
                .window
                .front()
                .map(|(at, _)| RELAY_WINDOW.saturating_sub(now.duration_since(*at)))
                .unwrap_or(Duration::from_millis(50));
            return BudgetDecision::Wait(wait.max(Duration::from_millis(10)));
        }
        if self.tokens < bytes as f64 {
            let wait_secs = (bytes as f64 - self.tokens) / RELAY_TARGET_BYTES_PER_SEC;
            return BudgetDecision::Wait(
                Duration::from_secs_f64(wait_secs).max(Duration::from_millis(10)),
            );
        }
        self.tokens -= bytes as f64;
        self.window_bytes += bytes;
        self.window.push_back((now, bytes));
        BudgetDecision::Allow
    }
}

fn browser_stats_enabled() -> bool {
    std::env::var("XGRASS_BROWSER_STATS")
        .map(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

#[derive(Debug, Default)]
struct StreamStats {
    frames_received: u64,
    frames_replaced: u64,
    frames_sent: u64,
    frames_too_large: u64,
    frames_budget_wait: u64,
    ack_timeouts: u64,
    acks: u64,
    bytes_sent: u64,
    ack_ms_total: u64,
    queue_ms_total: u64,
    first_frame_ms: u64,
    rtc_offers: u64,
    rtc_presented: u64,
    rtc_jpeg_pushed: u64,
}

impl StreamStats {
    fn log_summary(&self, tab_id: &str, seq: u64) {
        if !browser_stats_enabled() {
            return;
        }
        info!(
            tab_id,
            seq,
            frames_received = self.frames_received,
            frames_replaced = self.frames_replaced,
            frames_sent = self.frames_sent,
            frames_too_large = self.frames_too_large,
            frames_budget_wait = self.frames_budget_wait,
            ack_timeouts = self.ack_timeouts,
            acks = self.acks,
            bytes_sent = self.bytes_sent,
            avg_ack_ms = if self.acks > 0 {
                self.ack_ms_total / self.acks
            } else {
                0
            },
            avg_queue_ms = if self.frames_sent > 0 {
                self.queue_ms_total / self.frames_sent
            } else {
                0
            },
            first_frame_ms = self.first_frame_ms,
            rtc_offers = self.rtc_offers,
            rtc_presented = self.rtc_presented,
            rtc_jpeg_pushed = self.rtc_jpeg_pushed,
            "browser stream summary"
        );
    }
}

#[derive(Clone)]
struct ActiveSub {
    tab_id: String,
    instance: InstanceKind,
    target_id: String,
    session_id: String,
    width: f64,
    height: f64,
    dpr: f64,
    quality: QualityPreset,
    seq: u64,
    visible: bool,
    binary_frames: bool,
    relay: bool,
}

#[derive(Clone)]
struct PendingFrame {
    tab_id: String,
    seq: u64,
    frame_id: u64,
    metadata: Value,
    data_b64: String,
    received_at: Instant,
}

struct InflightFrame {
    seq: u64,
    frame_id: u64,
    sent_at: Instant,
}

#[derive(Debug, Clone, Copy)]
struct AckOutcome {
    pressure: bool,
    restart_profile: bool,
}

#[derive(Default)]
struct PumpResult {
    restart_profile: bool,
    closed: bool,
    sent: bool,
}

struct StreamFrames {
    pending: Option<PendingFrame>,
    inflight: Option<InflightFrame>,
    next_frame_id: u64,
    budget: RelayBudget,
    adaptive: AdaptiveController,
    last_sent_at: Option<Instant>,
    retry_at: Option<Instant>,
    started_at: Instant,
    first_frame_at: Option<Instant>,
    stats: StreamStats,
}

impl StreamFrames {
    fn new(now: Instant) -> Self {
        Self {
            pending: None,
            inflight: None,
            next_frame_id: 1,
            budget: RelayBudget::new(now),
            adaptive: AdaptiveController::new(now),
            last_sent_at: None,
            retry_at: None,
            started_at: now,
            first_frame_at: None,
            stats: StreamStats::default(),
        }
    }

    fn reset_subscription(&mut self) {
        self.pending = None;
        self.inflight = None;
        self.retry_at = None;
        self.last_sent_at = None;
    }

    fn push_frame(&mut self, tab_id: &str, seq: u64, metadata: Value, data_b64: String) {
        if self.pending.is_some() {
            self.stats.frames_replaced += 1;
        }
        self.stats.frames_received += 1;
        let frame_id = self.next_frame_id;
        self.next_frame_id = self.next_frame_id.saturating_add(1);
        self.pending = Some(PendingFrame {
            tab_id: tab_id.to_string(),
            seq,
            frame_id,
            metadata,
            data_b64,
            received_at: Instant::now(),
        });
    }

    fn acknowledge(&mut self, seq: u64, frame_id: u64, now: Instant) -> Option<AckOutcome> {
        let inflight = self.inflight.as_ref()?;
        if inflight.seq != seq || frame_id < inflight.frame_id {
            return None;
        }
        let rtt = now.duration_since(inflight.sent_at);
        self.inflight = None;
        self.stats.acks += 1;
        self.stats.ack_ms_total = self
            .stats
            .ack_ms_total
            .saturating_add(rtt.as_millis().min(u64::MAX as u128) as u64);
        if rtt > Duration::from_millis(350) {
            Some(AckOutcome {
                pressure: true,
                restart_profile: self.adaptive.note_pressure(now),
            })
        } else {
            Some(AckOutcome {
                pressure: false,
                restart_profile: false,
            })
        }
    }

    fn note_ack_ok(&mut self, now: Instant) -> bool {
        self.adaptive.note_ok(now)
    }

    fn build_message(
        &self,
        frame: &PendingFrame,
        active: &ActiveSub,
    ) -> Option<(BrowserStreamMessage, usize)> {
        if active.binary_frames {
            let header = json!({
                "tabId": frame.tab_id,
                "seq": frame.seq,
                "frameId": frame.frame_id,
                "viewportWidth": active.width,
                "viewportHeight": active.height,
                "dpr": active.dpr,
                "metadata": frame.metadata,
            });
            let jpeg = base64::engine::general_purpose::STANDARD
                .decode(frame.data_b64.as_bytes())
                .ok()?;
            let bytes = encode_binary_frame(&header, &jpeg)?;
            let size = bytes.len();
            Some((BrowserStreamMessage::Binary(bytes), size))
        } else {
            let value = json!({
                "type": "frame",
                "tabId": frame.tab_id,
                "seq": frame.seq,
                "frameId": frame.frame_id,
                "data": frame.data_b64,
                "metadata": frame.metadata,
            });
            let size = value.to_string().len();
            Some((BrowserStreamMessage::Json(value), size))
        }
    }

    fn pump(
        &mut self,
        active: &ActiveSub,
        frame_tx: &mpsc::Sender<BrowserStreamMessage>,
        now: Instant,
    ) -> PumpResult {
        self.retry_at = None;
        if !active.visible {
            self.pending = None;
            return PumpResult::default();
        }
        if active.binary_frames {
            if let Some(inflight) = self.inflight.as_ref() {
                let deadline = inflight.sent_at + FRAME_ACK_TIMEOUT;
                if now < deadline {
                    if self.pending.is_some() || self.first_frame_at.is_some() {
                        // Wake even without a pending frame so a lost first-frame
                        // ACK on a static page requests a fresh capture.
                        self.retry_at = Some(deadline);
                    }
                    return PumpResult::default();
                }
                self.inflight = None;
                self.stats.ack_timeouts += 1;
                let changed = self.adaptive.note_pressure(now);
                if self.pending.is_none() || changed {
                    self.pending = None;
                    return PumpResult {
                        restart_profile: true,
                        ..Default::default()
                    };
                }
                // A newer pending frame already exists: send it now instead
                // of waiting for another capture.
            }
        } else {
            self.inflight = None;
        }
        let Some(pending) = self.pending.as_ref() else {
            return PumpResult::default();
        };
        if pending.seq != active.seq || pending.tab_id != active.tab_id {
            self.pending = None;
            return PumpResult::default();
        }
        let profile = self.adaptive.profile();
        let interval = Duration::from_millis(1000 / profile.target_fps.max(1) as u64);
        if let Some(last) = self.last_sent_at {
            let next = last + interval;
            if now < next {
                self.retry_at = Some(next);
                return PumpResult::default();
            }
        }
        let permit = match frame_tx.try_reserve() {
            Ok(permit) => permit,
            Err(mpsc::error::TrySendError::Full(())) => {
                self.retry_at = Some(now + Duration::from_millis(10));
                return PumpResult::default();
            }
            Err(mpsc::error::TrySendError::Closed(())) => {
                return PumpResult {
                    closed: true,
                    ..Default::default()
                }
            }
        };
        let frame = self.pending.as_ref().expect("checked pending");
        let Some((message, size)) = self.build_message(frame, active) else {
            self.pending = None;
            self.stats.frames_too_large += 1;
            let changed = self.adaptive.note_pressure(now);
            return PumpResult {
                restart_profile: changed,
                ..Default::default()
            };
        };
        if size > MAX_FRAME_BYTES {
            self.pending = None;
            self.stats.frames_too_large += 1;
            let changed = self.adaptive.note_pressure(now);
            return PumpResult {
                restart_profile: changed,
                ..Default::default()
            };
        }
        if active.relay {
            match self.budget.try_charge(size, now) {
                BudgetDecision::Allow => {}
                BudgetDecision::Wait(wait) => {
                    self.stats.frames_budget_wait += 1;
                    self.retry_at = Some(now + wait);
                    if wait > Duration::from_millis(750) {
                        let changed = self.adaptive.note_pressure(now);
                        if changed {
                            self.pending = None;
                            return PumpResult {
                                restart_profile: true,
                                ..Default::default()
                            };
                        }
                    }
                    return PumpResult::default();
                }
                BudgetDecision::TooLarge => {
                    self.pending = None;
                    self.stats.frames_too_large += 1;
                    let changed = self.adaptive.note_pressure(now);
                    return PumpResult {
                        restart_profile: changed,
                        ..Default::default()
                    };
                }
            }
        }
        let frame = self.pending.take().expect("checked pending");
        let queue_ms = now
            .saturating_duration_since(frame.received_at)
            .as_millis()
            .min(u64::MAX as u128) as u64;
        self.stats.queue_ms_total = self.stats.queue_ms_total.saturating_add(queue_ms);
        permit.send(message);
        self.last_sent_at = Some(now);
        if self.first_frame_at.is_none() {
            self.first_frame_at = Some(now);
        }
        self.stats.frames_sent += 1;
        self.stats.bytes_sent = self.stats.bytes_sent.saturating_add(size as u64);
        if active.binary_frames {
            self.inflight = Some(InflightFrame {
                seq: frame.seq,
                frame_id: frame.frame_id,
                sent_at: now,
            });
            self.retry_at = Some(now + FRAME_ACK_TIMEOUT);
        }
        PumpResult {
            sent: true,
            ..Default::default()
        }
    }
}

fn parse_quality(msg: &Value) -> QualityPreset {
    match msg.get("quality").and_then(Value::as_str) {
        Some("smooth") => QualityPreset::Smooth,
        Some("sharp") => QualityPreset::Sharp,
        _ => QualityPreset::Balanced,
    }
}

fn parse_viewport(msg: &Value) -> Result<(f64, f64, f64), String> {
    let width = msg
        .get("width")
        .and_then(Value::as_f64)
        .ok_or("width is required")?;
    let height = msg
        .get("height")
        .and_then(Value::as_f64)
        .ok_or("height is required")?;
    let dpr = msg.get("dpr").and_then(Value::as_f64).unwrap_or(1.0);
    if !width.is_finite()
        || !height.is_finite()
        || !dpr.is_finite()
        || !(160.0..=4096.0).contains(&width)
        || !(120.0..=2160.0).contains(&height)
        || !(0.5..=4.0).contains(&dpr)
    {
        return Err("viewport width/height/dpr out of range".into());
    }
    Ok((width.round(), height.round(), dpr))
}

async fn send_event(outbound: &mpsc::Sender<Value>, value: Value) {
    let _ = outbound.send(value).await;
}

async fn send_tabs(inner: &Arc<HostInner>, outbound: &mpsc::Sender<Value>) {
    let tabs: Vec<Value> = {
        let state = inner.state.lock().expect("host state");
        let mut tabs: Vec<&TabRecord> = state.tabs.values().collect();
        tabs.sort_by(|a, b| a.id.cmp(&b.id));
        tabs.into_iter().map(TabRecord::json).collect()
    };
    send_event(outbound, json!({ "type": "tabs", "tabs": tabs })).await;
}

async fn start_screencast(
    instance: &Arc<Instance>,
    session: &str,
    target_id: &str,
    width: f64,
    height: f64,
    dpr: f64,
    quality: QualityPreset,
    profile: CaptureProfile,
) -> Result<(), CdpError> {
    // Restarting (resize / reselect / adaptive quality) must stop the previous
    // screencast first; a second Page.startScreencast while active is rejected.
    let _ = instance
        .cdp
        .call(Some(session), "Page.stopScreencast", json!({}))
        .await;
    let _ = instance
        .cdp
        .call(
            None,
            "Target.activateTarget",
            json!({ "targetId": target_id }),
        )
        .await;
    let _ = instance
        .cdp
        .call(Some(session), "Page.bringToFront", json!({}))
        .await;
    let _ = instance
        .cdp
        .call(
            Some(session),
            "Emulation.setDeviceMetricsOverride",
            json!({
                "width": width.round() as u32,
                "height": height.round() as u32,
                "deviceScaleFactor": dpr,
                "mobile": false,
            }),
        )
        .await;
    let (max_width, max_height) =
        capture_dimensions(width, height, dpr, profile.max_width, profile.max_height);
    instance
        .cdp
        .call(
            Some(session),
            "Page.startScreencast",
            json!({
                "format": "jpeg",
                "quality": effective_jpeg_quality(quality, profile),
                "maxWidth": max_width,
                "maxHeight": max_height,
                "everyNthFrame": quality.every_nth_frame(),
            }),
        )
        .await
        .map(|_| ())
}

fn frame_metadata(raw: Option<&Value>, width: f64, height: f64, dpr: f64) -> Value {
    let meta = raw.cloned().unwrap_or(Value::Null);
    let device_width = meta
        .get("deviceWidth")
        .and_then(Value::as_f64)
        .unwrap_or(width * dpr);
    let device_height = meta
        .get("deviceHeight")
        .and_then(Value::as_f64)
        .unwrap_or(height * dpr);
    let page_scale = meta
        .get("pageScaleFactor")
        .and_then(Value::as_f64)
        .unwrap_or(1.0);
    json!({
        "deviceWidth": device_width,
        "deviceHeight": device_height,
        "pageScaleFactor": page_scale,
        "offsetTop": meta.get("offsetTop").cloned().unwrap_or(json!(0)),
        "offsetLeft": meta.get("offsetLeft").cloned().unwrap_or(json!(0)),
        "scrollOffsetX": meta.get("scrollOffsetX").cloned().unwrap_or(json!(0)),
        "scrollOffsetY": meta.get("scrollOffsetY").cloned().unwrap_or(json!(0)),
        "viewportWidth": width,
        "viewportHeight": height,
        "dpr": dpr,
    })
}

async fn active_instance(inner: &Arc<HostInner>, active: &ActiveSub) -> Option<Arc<Instance>> {
    inner
        .state
        .lock()
        .expect("host state")
        .instances
        .get(&active.instance)
        .cloned()
}

fn virtual_key_code(key: &str, code: &str) -> Option<u32> {
    let by_key = match key {
        "Enter" => 13,
        "Backspace" => 8,
        "Tab" => 9,
        "Escape" => 27,
        " " => 32,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "Delete" => 46,
        "Home" => 36,
        "End" => 35,
        "PageUp" => 33,
        "PageDown" => 34,
        "Shift" => 16,
        "Control" => 17,
        "Alt" => 18,
        "Meta" => 91,
        "F1" => 112,
        "F2" => 113,
        "F3" => 114,
        "F4" => 115,
        "F5" => 116,
        "F6" => 117,
        "F7" => 118,
        "F8" => 119,
        "F9" => 120,
        "F10" => 121,
        "F11" => 122,
        "F12" => 123,
        _ => {
            if key.len() == 1 {
                let ch = key.chars().next().unwrap().to_ascii_uppercase();
                if ch.is_ascii_alphanumeric() {
                    ch as u32
                } else {
                    0
                }
            } else {
                0
            }
        }
    };
    if by_key != 0 {
        return Some(by_key);
    }
    if let Some(rest) = code.strip_prefix("Key") {
        if rest.len() == 1 {
            return Some(rest.chars().next().unwrap().to_ascii_uppercase() as u32);
        }
    }
    if let Some(rest) = code.strip_prefix("Digit") {
        if rest.len() == 1 {
            return Some(rest.chars().next().unwrap() as u32);
        }
    }
    None
}

async fn setup_subscription(
    inner: &Arc<HostInner>,
    outbound: &mpsc::Sender<Value>,
    active_slot: &Arc<Mutex<Option<ActiveSub>>>,
    frames: &mut StreamFrames,
    tab_id: &str,
    width: f64,
    height: f64,
    dpr: f64,
    quality: QualityPreset,
    binary_frames: bool,
    relay: bool,
) -> bool {
    let tab_info = {
        let state = inner.state.lock().expect("host state");
        state.tabs.get(tab_id).map(|tab| {
            (
                tab.instance,
                tab.target_id.clone(),
                tab.session_id.clone(),
                state.instances.get(&tab.instance).cloned(),
            )
        })
    };
    let Some((instance_kind, target_id, session_id, instance)) = tab_info else {
        send_event(
            outbound,
            json!({ "type": "error", "code": "TAB_NOT_FOUND", "message": "browser tab not found" }),
        )
        .await;
        return false;
    };
    let Some(instance) = instance else {
        send_event(outbound, json!({ "type": "error", "code": "BROWSER_EXITED", "message": "browser is not running" })).await;
        return false;
    };
    let prev_active = active_slot.lock().expect("active sub").clone();
    if let Some(prev) = prev_active.as_ref() {
        // Duplicate subscribe for the exact same live subscription is a no-op
        // (resend the ack, keep sequence/frame ids and capture running).
        if prev.tab_id == tab_id
            && prev.instance == instance_kind
            && prev.target_id == target_id
            && prev.session_id == session_id
            && prev.width == width
            && prev.height == height
            && prev.dpr == dpr
            && prev.quality == quality
            && prev.visible
            && prev.binary_frames == binary_frames
            && prev.relay == relay
        {
            send_event(
                outbound,
                json!({
                    "type": "subscribed",
                    "tabId": tab_id,
                    "seq": prev.seq,
                    "width": width,
                    "height": height,
                    "dpr": dpr,
                    "quality": quality.as_str(),
                    "binary": binary_frames,
                }),
            )
            .await;
            return true;
        }
    }
    let next_seq = prev_active
        .as_ref()
        .map(|sub| sub.seq.saturating_add(1))
        .unwrap_or(1);
    if let Some(prev) = prev_active {
        if let Some(prev_instance) = active_instance(inner, &prev).await {
            let _ = prev_instance
                .cdp
                .call(Some(&prev.session_id), "Page.stopScreencast", json!({}))
                .await;
        }
    }
    *active_slot.lock().expect("active sub") = None;
    frames.reset_subscription();
    let profile = frames.adaptive.profile();
    if let Err(error) = start_screencast(
        &instance,
        &session_id,
        &target_id,
        width,
        height,
        dpr,
        quality,
        profile,
    )
    .await
    {
        send_event(
            outbound,
            json!({ "type": "error", "code": "BROWSER_STREAM_FAILED", "message": error.message }),
        )
        .await;
        return false;
    }
    {
        let mut slot = active_slot.lock().expect("active sub");
        *slot = Some(ActiveSub {
            tab_id: tab_id.to_string(),
            instance: instance_kind,
            target_id,
            session_id,
            width,
            height,
            dpr,
            quality,
            seq: next_seq,
            visible: true,
            binary_frames,
            relay,
        });
    }
    send_event(
        outbound,
        json!({
            "type": "subscribed",
            "tabId": tab_id,
            "seq": next_seq,
            "width": width,
            "height": height,
            "dpr": dpr,
            "quality": quality.as_str(),
            "binary": binary_frames,
        }),
    )
    .await;
    send_tabs(inner, outbound).await;
    true
}

/// Restart capture for the current subscription after an adaptive profile
/// change (or visibility resume) without changing the subscription generation.
async fn restart_active_screencast(
    inner: &Arc<HostInner>,
    outbound: &mpsc::Sender<Value>,
    active_slot: &Arc<Mutex<Option<ActiveSub>>>,
    frames: &mut StreamFrames,
) {
    let current = active_slot.lock().expect("active sub").clone();
    let Some(current) = current else { return };
    if !current.visible {
        return;
    }
    let Some(instance) = active_instance(inner, &current).await else {
        send_event(outbound, json!({ "type": "error", "code": "BROWSER_EXITED", "message": "browser is not running" })).await;
        return;
    };
    frames.pending = None;
    frames.inflight = None;
    frames.retry_at = None;
    let profile = frames.adaptive.profile();
    if let Err(error) = start_screencast(
        &instance,
        &current.session_id,
        &current.target_id,
        current.width,
        current.height,
        current.dpr,
        current.quality,
        profile,
    )
    .await
    {
        send_event(
            outbound,
            json!({ "type": "error", "code": "BROWSER_STREAM_FAILED", "message": error.message }),
        )
        .await;
    }
}

async fn set_subscription_visible(
    inner: &Arc<HostInner>,
    outbound: &mpsc::Sender<Value>,
    active_slot: &Arc<Mutex<Option<ActiveSub>>>,
    frames: &mut StreamFrames,
    visible: bool,
) {
    let current = active_slot.lock().expect("active sub").clone();
    let Some(current) = current else {
        send_event(
            outbound,
            json!({ "type": "error", "code": "TAB_NOT_FOUND", "message": "no subscribed tab" }),
        )
        .await;
        return;
    };
    if current.visible == visible {
        return;
    }
    frames.pending = None;
    frames.inflight = None;
    frames.retry_at = None;
    {
        let mut slot = active_slot.lock().expect("active sub");
        if let Some(slot) = slot.as_mut() {
            if slot.seq == current.seq {
                slot.visible = visible;
            }
        }
    }
    if visible {
        restart_active_screencast(inner, outbound, active_slot, frames).await;
    } else if let Some(instance) = active_instance(inner, &current).await {
        let _ = instance
            .cdp
            .call(Some(&current.session_id), "Page.stopScreencast", json!({}))
            .await;
    }
}

struct ActiveRtc {
    rtc_id: String,
    tab_id: String,
    seq: u64,
    presented: bool,
    session: crate::browser_rtc::RtcSession,
}

fn stop_stream_rtc(
    inner: &HostInner,
    stream_id: u64,
    rtc: &mut Option<ActiveRtc>,
    control_tx: &mpsc::Sender<Value>,
) {
    let Some(active) = rtc.take() else {
        return;
    };
    let rtc_id = active.rtc_id.clone();
    let seq = active.seq;
    active.session.stop();
    inner.rtc.release(stream_id, Some(&rtc_id));
    let _ = control_tx.try_send(json!({
        "type": "rtcStop",
        "rtcId": rtc_id,
        "seq": seq,
    }));
}

fn rtc_ice_candidates(msg: &Value) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    let mut push = |value: &Value| {
        if let Some(candidate) = value.as_str().filter(|text| !text.is_empty()) {
            out.push((candidate.to_string(), 0));
            return;
        }
        let Some(candidate) = value
            .get("candidate")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
        else {
            return;
        };
        let mline = value
            .get("sdpMLineIndex")
            .and_then(Value::as_u64)
            .or_else(|| {
                value
                    .get("sdpMLineIndex")
                    .and_then(Value::as_i64)
                    .and_then(|n| u64::try_from(n).ok())
            })
            .unwrap_or(0) as u32;
        out.push((candidate.to_string(), mline));
    };
    if let Some(candidate) = msg.get("candidate") {
        push(candidate);
    }
    if let Some(list) = msg.get("candidates").and_then(Value::as_array) {
        for candidate in list {
            push(candidate);
        }
    }
    out
}

async fn capture_tab_jpeg(instance: &Instance, session_id: &str) -> Option<Vec<u8>> {
    let shot = instance
        .cdp
        .call(
            Some(session_id),
            "Page.captureScreenshot",
            json!({
                "format": "jpeg",
                "quality": 70,
                "captureBeyondViewport": false
            }),
        )
        .await
        .ok()?;
    let data = shot.get("data").and_then(Value::as_str)?;
    base64::engine::general_purpose::STANDARD
        .decode(data.as_bytes())
        .ok()
        .filter(|bytes| bytes.len() >= 2)
}

/// Ordered input worker: isolates potentially slow CDP input calls from the
/// stream loop so preview frames and control messages are never blocked while
/// key/mouse ordering is preserved.
async fn subscription_input_worker(
    inner: Arc<HostInner>,
    outbound: mpsc::Sender<Value>,
    active_slot: Arc<Mutex<Option<ActiveSub>>>,
    mut rx: mpsc::Receiver<Value>,
) {
    while let Some(first) = rx.recv().await {
        let mut batch = vec![first];
        while let Ok(next) = rx.try_recv() {
            batch.push(next);
        }
        for msg in coalesce_stream_messages(batch) {
            let kind = msg.get("type").and_then(Value::as_str).unwrap_or_default();
            let Some(current) = active_slot.lock().expect("active sub").clone() else {
                send_event(
                    &outbound,
                    json!({ "type": "error", "code": "TAB_NOT_FOUND", "message": "no subscribed tab" }),
                )
                .await;
                continue;
            };
            let expected_seq = msg.get("seq").and_then(Value::as_u64);
            if expected_seq != Some(current.seq) {
                send_event(
                    &outbound,
                    json!({ "type": "error", "code": "STALE_SUBSCRIPTION", "message": "input belongs to an older subscription" }),
                )
                .await;
                continue;
            }
            let (exists, instance) = {
                let state = inner.state.lock().expect("host state");
                let exists = state.tabs.get(&current.tab_id).is_some_and(|tab| {
                    tab.session_id == current.session_id && tab.target_id == current.target_id
                });
                (exists, state.instances.get(&current.instance).cloned())
            };
            if !exists {
                {
                    let mut slot = active_slot.lock().expect("active sub");
                    if slot.as_ref().is_some_and(|item| item.seq == current.seq) {
                        *slot = None;
                    }
                }
                send_event(
                    &outbound,
                    json!({ "type": "error", "code": "TAB_NOT_FOUND", "message": "browser tab was closed" }),
                )
                .await;
                continue;
            }
            let Some(instance) = instance else {
                send_event(
                    &outbound,
                    json!({ "type": "error", "code": "BROWSER_EXITED", "message": "browser is not running" }),
                )
                .await;
                continue;
            };
            dispatch_input(&inner, &outbound, &instance, &current, kind, &msg).await;
        }
    }
}

async fn dispatch_input(
    inner: &Arc<HostInner>,
    outbound: &mpsc::Sender<Value>,
    instance: &Arc<Instance>,
    active: &ActiveSub,
    kind: &str,
    msg: &Value,
) {
    // User input is watch-only while an Agent controls its own tab; the UI
    // overlay is defense in depth. User tabs are never gated here.
    let controlled_by_agent = {
        let state = inner.state.lock().expect("host state");
        state.tabs.get(&active.tab_id).is_some_and(|tab| {
            matches!(tab.owner, TabOwner::Worker(_)) && tab.controller != TabController::User
        })
    };
    if controlled_by_agent {
        let _ = outbound
            .send(json!({ "type": "error", "code": "USER_CONTROLLING", "message": "the agent is controlling this tab; take control first" }))
            .await;
        return;
    }
    let session = active.session_id.as_str();
    let error = |code: &str, message: String| {
        let outbound = outbound.clone();
        let code = code.to_string();
        async move {
            let _ = outbound
                .send(json!({ "type": "error", "code": code, "message": message }))
                .await;
        }
    };
    match kind {
        "navigate" => {
            let raw = msg.get("url").and_then(Value::as_str).unwrap_or_default();
            let url = match validate_navigation_url(raw, Some(instance.cdp.port())) {
                Ok(url) => url,
                Err(err) => {
                    error(&err.code, err.message).await;
                    return;
                }
            };
            match instance
                .cdp
                .call(Some(session), "Page.navigate", json!({ "url": url }))
                .await
            {
                Ok(result) => {
                    if let Some(error_text) = result
                        .get("errorText")
                        .and_then(Value::as_str)
                        .filter(|text| !text.is_empty())
                    {
                        error(
                            "NAVIGATION_FAILED",
                            format!("navigation failed: {error_text}"),
                        )
                        .await;
                        return;
                    }
                    let changed = {
                        let mut state = inner.state.lock().expect("host state");
                        if let Some(tab) = state.tabs.get_mut(&active.tab_id) {
                            tab.url = url.clone();
                            tab.doc_version = tab.doc_version.wrapping_add(1);
                            tab.refs.clear();
                            Some(tab.id.clone())
                        } else {
                            None
                        }
                    };
                    if let Some(id) = changed {
                        let _ = inner.host_events.send(HostEvent::TabUpdated(id));
                    }
                }
                Err(err) => error("NAVIGATION_FAILED", err.message).await,
            }
        }
        "back" | "forward" => {
            let history = match instance
                .cdp
                .call(Some(session), "Page.getNavigationHistory", json!({}))
                .await
            {
                Ok(value) => value,
                Err(err) => {
                    error("NAVIGATION_FAILED", err.message).await;
                    return;
                }
            };
            let index = history
                .get("currentIndex")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let entries = history
                .get("entries")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let target_index = if kind == "back" { index - 1 } else { index + 1 };
            let Some(entry) = entries.get(target_index as usize) else {
                return;
            };
            let Some(entry_id) = entry.get("id").and_then(Value::as_i64) else {
                return;
            };
            if let Err(err) = instance
                .cdp
                .call(
                    Some(session),
                    "Page.navigateToHistoryEntry",
                    json!({ "entryId": entry_id }),
                )
                .await
            {
                error("NAVIGATION_FAILED", err.message).await;
            }
        }
        "reload" => {
            if let Err(err) = instance
                .cdp
                .call(
                    Some(session),
                    "Page.reload",
                    json!({ "ignoreCache": false }),
                )
                .await
            {
                error("NAVIGATION_FAILED", err.message).await;
            }
        }
        "pointer" => {
            let event_type = match msg.get("event").and_then(Value::as_str) {
                Some("mousePressed" | "mouseReleased" | "mouseMoved") => {
                    msg.get("event").and_then(Value::as_str).unwrap_or_default()
                }
                _ => {
                    error(
                        "INVALID_ARGUMENTS",
                        "pointer event must be mousePressed, mouseReleased or mouseMoved".into(),
                    )
                    .await;
                    return;
                }
            };
            let Some(x) = msg.get("x").and_then(Value::as_f64) else {
                error("INVALID_ARGUMENTS", "pointer x is required".into()).await;
                return;
            };
            let Some(y) = msg.get("y").and_then(Value::as_f64) else {
                error("INVALID_ARGUMENTS", "pointer y is required".into()).await;
                return;
            };
            if !x.is_finite() || !y.is_finite() {
                error(
                    "INVALID_ARGUMENTS",
                    "pointer coordinates must be finite".into(),
                )
                .await;
                return;
            }
            let clamped_x = x.clamp(0.0, active.width);
            let clamped_y = y.clamp(0.0, active.height);
            let button = match msg.get("button").and_then(Value::as_str).unwrap_or("left") {
                "left" => "left",
                "right" => "right",
                "middle" => "middle",
                "none" => "none",
                _ => {
                    error("INVALID_ARGUMENTS", "unknown mouse button".into()).await;
                    return;
                }
            };
            if event_type == "mouseMoved" {
                let _ = instance
                    .cdp
                    .call(
                        Some(session),
                        "Input.dispatchMouseEvent",
                        json!({ "type": "mouseMoved", "x": clamped_x, "y": clamped_y, "button": "none", "buttons": 0 }),
                    )
                    .await;
                return;
            }
            let buttons = match button {
                "right" => 2,
                "middle" => 4,
                _ => 1,
            };
            let click_count = msg
                .get("clickCount")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .clamp(1, 3);
            let _ = instance
                .cdp
                .call(
                    Some(session),
                    "Input.dispatchMouseEvent",
                    json!({
                        "type": event_type,
                        "x": clamped_x,
                        "y": clamped_y,
                        "button": button,
                        "buttons": if event_type == "mousePressed" { buttons } else { 0 },
                        "clickCount": click_count,
                    }),
                )
                .await;
        }
        "wheel" => {
            let delta_x = msg
                .get("deltaX")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .clamp(-5000.0, 5000.0);
            let delta_y = msg
                .get("deltaY")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .clamp(-5000.0, 5000.0);
            let x = msg
                .get("x")
                .and_then(Value::as_f64)
                .unwrap_or(active.width / 2.0)
                .clamp(0.0, active.width);
            let y = msg
                .get("y")
                .and_then(Value::as_f64)
                .unwrap_or(active.height / 2.0)
                .clamp(0.0, active.height);
            let _ = instance
                .cdp
                .call(
                    Some(session),
                    "Input.dispatchMouseEvent",
                    json!({
                        "type": "mouseWheel",
                        "x": x,
                        "y": y,
                        "deltaX": delta_x,
                        "deltaY": delta_y,
                    }),
                )
                .await;
        }
        "key" => {
            let phase = match msg.get("phase").and_then(Value::as_str) {
                Some("down") => "keyDown",
                Some("up") => "keyUp",
                _ => {
                    error("INVALID_ARGUMENTS", "key phase must be down or up".into()).await;
                    return;
                }
            };
            let key = msg.get("key").and_then(Value::as_str).unwrap_or_default();
            let code = msg.get("code").and_then(Value::as_str).unwrap_or_default();
            let modifiers = msg
                .get("modifiers")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .min(15);
            if key.is_empty() || key.chars().count() > 32 || code.chars().count() > 32 {
                error("INVALID_ARGUMENTS", "invalid key event".into()).await;
                return;
            }
            let text = msg
                .get("text")
                .and_then(Value::as_str)
                .filter(|text| text.len() <= 32);
            let mut params = json!({
                "type": phase,
                "key": key,
                "code": code,
                "modifiers": modifiers,
            });
            if let Some(vk) = virtual_key_code(key, code) {
                params["windowsVirtualKeyCode"] = json!(vk);
                params["nativeVirtualKeyCode"] = json!(vk);
            }
            if phase == "keyDown" {
                let printable = key.chars().count() == 1 && (modifiers & !8) == 0;
                if let Some(text) = text {
                    params["text"] = json!(text);
                } else if printable {
                    params["text"] = json!(key);
                }
            }
            if let Err(err) = instance
                .cdp
                .call(Some(session), "Input.dispatchKeyEvent", params)
                .await
            {
                error("INPUT_FAILED", err.message).await;
            }
        }
        "text" => {
            let Some(text) = msg.get("text").and_then(Value::as_str) else {
                error("INVALID_ARGUMENTS", "text is required".into()).await;
                return;
            };
            if text.is_empty() || text.len() > MAX_TEXT_INPUT {
                error(
                    "INVALID_ARGUMENTS",
                    "text input is empty or exceeds the length limit".into(),
                )
                .await;
                return;
            }
            if let Err(err) = instance
                .cdp
                .call(Some(session), "Input.insertText", json!({ "text": text }))
                .await
            {
                error("INPUT_FAILED", err.message).await;
            }
        }
        _ => {}
    }
}

/// Collapse bursts of stream input that arrive while one CDP call is in
/// flight: consecutive `mouseMoved` events keep only the last position and
/// consecutive wheel events sum their deltas. Never crosses a different
/// message type or a press/release boundary.
pub(crate) fn coalesce_stream_messages(messages: Vec<Value>) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::with_capacity(messages.len());
    for msg in messages {
        let kind = msg.get("type").and_then(Value::as_str).unwrap_or_default();
        let is_move =
            kind == "pointer" && msg.get("event").and_then(Value::as_str) == Some("mouseMoved");
        if is_move
            && out.last().is_some_and(|last| {
                last.get("type").and_then(Value::as_str) == Some("pointer")
                    && last.get("event").and_then(Value::as_str) == Some("mouseMoved")
            })
        {
            *out.last_mut().expect("checked") = msg;
            continue;
        }
        if kind == "wheel"
            && out
                .last()
                .is_some_and(|last| last.get("type").and_then(Value::as_str) == Some("wheel"))
        {
            let last = out.last_mut().expect("checked");
            let delta_x = last.get("deltaX").and_then(Value::as_f64).unwrap_or(0.0)
                + msg.get("deltaX").and_then(Value::as_f64).unwrap_or(0.0);
            let delta_y = last.get("deltaY").and_then(Value::as_f64).unwrap_or(0.0)
                + msg.get("deltaY").and_then(Value::as_f64).unwrap_or(0.0);
            let mut merged = last.clone();
            if let Some(object) = merged.as_object_mut() {
                object.insert("deltaX".into(), json!(delta_x));
                object.insert("deltaY".into(), json!(delta_y));
                for field in ["x", "y", "seq"] {
                    if let Some(value) = msg.get(field) {
                        object.insert(field.into(), value.clone());
                    }
                }
            }
            *last = merged;
            continue;
        }
        out.push(msg);
    }
    out
}

async fn subscription_loop(
    inner: Arc<HostInner>,
    _app_key: String,
    outbound: BrowserStreamOutbound,
    mut inbound: mpsc::Receiver<Value>,
    options: BrowserStreamOptions,
) {
    let BrowserStreamOutbound {
        control: control_tx,
        frames: frame_tx,
    } = outbound;
    let mut host_rx = inner.host_events.subscribe();
    let mut cdp_rx = inner.cdp_events.subscribe();
    let active_slot: Arc<Mutex<Option<ActiveSub>>> = Arc::new(Mutex::new(None));
    let (input_tx, input_rx) = mpsc::channel::<Value>(128);
    let worker = tokio::spawn(subscription_input_worker(
        inner.clone(),
        control_tx.clone(),
        active_slot.clone(),
        input_rx,
    ));
    let mut frames = StreamFrames::new(Instant::now());
    let mut restart_after_select = false;
    let stream_id = inner.stream_ids.fetch_add(1, Ordering::Relaxed);
    let mut active_rtc: Option<ActiveRtc> = None;
    send_event(&control_tx, json!({ "type": "stream_open" })).await;
    loop {
        let wake = frames.retry_at;
        tokio::select! {
            msg = inbound.recv() => {
                let Some(first) = msg else { break };
                let mut batch = vec![first];
                while let Ok(next) = inbound.try_recv() {
                    batch.push(next);
                }
                for msg in coalesce_stream_messages(batch) {
                    let kind = msg.get("type").and_then(Value::as_str).unwrap_or_default();
                    match kind {
                        "subscribe" => {
                            let Some(tab_id) = msg.get("tabId").and_then(Value::as_str) else {
                                send_event(&control_tx, json!({ "type": "error", "code": "INVALID_ARGUMENTS", "message": "subscribe requires tabId" })).await;
                                continue;
                            };
                            let (width, height, dpr) = match parse_viewport(&msg) {
                                Ok(values) => values,
                                Err(message) => {
                                    send_event(&control_tx, json!({ "type": "error", "code": "INVALID_ARGUMENTS", "message": message })).await;
                                    continue;
                                }
                            };
                            let previous_tab = active_slot
                                .lock()
                                .expect("active sub")
                                .as_ref()
                                .map(|sub| sub.tab_id.clone());
                            setup_subscription(
                                &inner,
                                &control_tx,
                                &active_slot,
                                &mut frames,
                                tab_id,
                                width,
                                height,
                                dpr,
                                parse_quality(&msg),
                                options.binary_frames,
                                options.relay,
                            ).await;
                            let current_tab = active_slot
                                .lock()
                                .expect("active sub")
                                .as_ref()
                                .map(|sub| (sub.tab_id.clone(), sub.seq));
                            if let Some((tab, seq)) = current_tab {
                                if previous_tab.as_deref() != Some(tab.as_str()) {
                                    stop_stream_rtc(&inner, stream_id, &mut active_rtc, &control_tx);
                                } else if let Some(rtc) = active_rtc.as_mut() {
                                    rtc.seq = seq;
                                    rtc.session.seq = seq;
                                }
                            }
                        }
                        "resize" => {
                            let Some(current) = active_slot.lock().expect("active sub").clone() else {
                                send_event(&control_tx, json!({ "type": "error", "code": "TAB_NOT_FOUND", "message": "no subscribed tab" })).await;
                                continue;
                            };
                            let (width, height, dpr) = match parse_viewport(&msg) {
                                Ok(values) => values,
                                Err(message) => {
                                    send_event(&control_tx, json!({ "type": "error", "code": "INVALID_ARGUMENTS", "message": message })).await;
                                    continue;
                                }
                            };
                            let Some(instance) = active_instance(&inner, &current).await else {
                                send_event(&control_tx, json!({ "type": "error", "code": "BROWSER_EXITED", "message": "browser is not running" })).await;
                                continue;
                            };
                            let seq = current.seq + 1;
                            let quality = if msg.get("quality").is_some() {
                                parse_quality(&msg)
                            } else {
                                current.quality
                            };
                            frames.reset_subscription();
                            let profile = frames.adaptive.profile();
                            if let Err(error) = start_screencast(
                                &instance,
                                &current.session_id,
                                &current.target_id,
                                width,
                                height,
                                dpr,
                                quality,
                                profile,
                            ).await {
                                send_event(&control_tx, json!({ "type": "error", "code": "BROWSER_STREAM_FAILED", "message": error.message })).await;
                                continue;
                            }
                            {
                                let mut slot = active_slot.lock().expect("active sub");
                                *slot = Some(ActiveSub {
                                    width,
                                    height,
                                    dpr,
                                    quality,
                                    seq,
                                    ..current.clone()
                                });
                            }
                            if let Some(rtc) = active_rtc.as_mut() {
                                if rtc.tab_id == current.tab_id {
                                    rtc.seq = seq;
                                    rtc.session.seq = seq;
                                } else {
                                    stop_stream_rtc(&inner, stream_id, &mut active_rtc, &control_tx);
                                }
                            }
                            send_event(
                                &control_tx,
                                json!({
                                    "type": "subscribed",
                                    "tabId": current.tab_id,
                                    "seq": seq,
                                    "width": width,
                                    "height": height,
                                    "dpr": dpr,
                                    "quality": quality.as_str(),
                                    "binary": options.binary_frames,
                                }),
                            ).await;
                        }
                        "frameAck" => {
                            let seq = msg.get("seq").and_then(Value::as_u64).unwrap_or(0);
                            let frame_id = msg.get("frameId").and_then(Value::as_u64).unwrap_or(0);
                            let current = active_slot.lock().expect("active sub").clone();
                            if current.as_ref().is_some_and(|sub| sub.seq == seq) {
                                let now = Instant::now();
                                if let Some(ack) = frames.acknowledge(seq, frame_id, now) {
                                    if ack.restart_profile
                                        || (!ack.pressure && frames.note_ack_ok(now))
                                    {
                                        restart_after_select = true;
                                    }
                                }
                            }
                        }
                        "setVisible" => {
                            let Some(visible) = msg.get("visible").and_then(Value::as_bool) else {
                                send_event(&control_tx, json!({ "type": "error", "code": "INVALID_ARGUMENTS", "message": "setVisible requires visible" })).await;
                                continue;
                            };
                            if !visible {
                                stop_stream_rtc(&inner, stream_id, &mut active_rtc, &control_tx);
                            }
                            set_subscription_visible(
                                &inner,
                                &control_tx,
                                &active_slot,
                                &mut frames,
                                visible,
                            ).await;
                        }
                        "rtcOffer" => {
                            let Some(tab_id) = msg.get("tabId").and_then(Value::as_str) else {
                                send_event(&control_tx, json!({ "type": "error", "code": "INVALID_ARGUMENTS", "message": "rtcOffer requires tabId" })).await;
                                continue;
                            };
                            let seq = msg.get("seq").and_then(Value::as_u64).unwrap_or(0);
                            let sdp = msg.get("sdp").and_then(Value::as_str).unwrap_or_default();
                            let current = active_slot.lock().expect("active sub").clone();
                            let Some(current) = current else {
                                send_event(&control_tx, json!({ "type": "error", "code": "TAB_NOT_FOUND", "message": "no subscribed tab" })).await;
                                continue;
                            };
                            if current.tab_id != tab_id || current.seq != seq {
                                send_event(&control_tx, json!({ "type": "error", "code": "STALE_SUBSCRIPTION", "message": "rtcOffer does not match the active subscription" })).await;
                                continue;
                            }
                            if !current.visible {
                                send_event(&control_tx, json!({ "type": "error", "code": crate::browser_rtc::RTC_UNSUPPORTED, "message": "hidden panels do not start WebRTC" })).await;
                                continue;
                            }
                            frames.stats.rtc_offers = frames.stats.rtc_offers.saturating_add(1);
                            let rtc_id = format!("rtc-{}", uuid::Uuid::new_v4().simple());
                            if let Some(existing) = active_rtc.take() {
                                existing.session.stop();
                                inner.rtc.release(stream_id, Some(&existing.rtc_id));
                            }
                            if let Err(error) = inner.rtc.try_acquire(stream_id, rtc_id.clone()) {
                                send_event(&control_tx, json!({ "type": "error", "code": error.code, "message": error.message })).await;
                                continue;
                            }
                            match crate::browser_rtc::RtcSession::negotiate(
                                rtc_id.clone(),
                                sdp,
                                &current.tab_id,
                                current.seq,
                                control_tx.clone(),
                            ) {
                                Ok((session, answer)) => {
                                    send_event(
                                        &control_tx,
                                        json!({
                                            "type": "rtcAnswer",
                                            "tabId": current.tab_id,
                                            "seq": current.seq,
                                            "rtcId": rtc_id,
                                            "sdp": answer,
                                        }),
                                    ).await;
                                    if let Some(pending) = frames.pending.as_ref() {
                                        if let Ok(jpeg) = base64::engine::general_purpose::STANDARD
                                            .decode(pending.data_b64.as_bytes())
                                        {
                                            session.push_jpeg(&jpeg);
                                            frames.stats.rtc_jpeg_pushed =
                                                frames.stats.rtc_jpeg_pushed.saturating_add(1);
                                        }
                                    } else if let Some(instance) =
                                        active_instance(&inner, &current).await
                                    {
                                        if let Some(jpeg) =
                                            capture_tab_jpeg(&instance, &current.session_id).await
                                        {
                                            session.push_jpeg(&jpeg);
                                            frames.stats.rtc_jpeg_pushed =
                                                frames.stats.rtc_jpeg_pushed.saturating_add(1);
                                        }
                                    }
                                    active_rtc = Some(ActiveRtc {
                                        rtc_id,
                                        tab_id: current.tab_id,
                                        seq: current.seq,
                                        presented: false,
                                        session,
                                    });
                                }
                                Err(error) => {
                                    inner.rtc.release(stream_id, Some(&rtc_id));
                                    send_event(
                                        &control_tx,
                                        json!({ "type": "error", "code": error.code, "message": error.message }),
                                    ).await;
                                }
                            }
                        }
                        "rtcIce" => {
                            let Some(rtc_id) = msg.get("rtcId").and_then(Value::as_str) else {
                                continue;
                            };
                            let seq = msg.get("seq").and_then(Value::as_u64).unwrap_or(0);
                            let Some(rtc) = active_rtc.as_ref() else { continue };
                            if rtc.rtc_id != rtc_id || rtc.seq != seq {
                                continue;
                            }
                            if !inner.rtc.matches(stream_id, rtc_id) {
                                continue;
                            }
                            for (candidate, mline) in rtc_ice_candidates(&msg) {
                                rtc.session.add_ice(&candidate, mline);
                            }
                        }
                        "rtcPresented" => {
                            let Some(rtc_id) = msg.get("rtcId").and_then(Value::as_str) else {
                                continue;
                            };
                            let seq = msg.get("seq").and_then(Value::as_u64).unwrap_or(0);
                            let Some(rtc) = active_rtc.as_mut() else { continue };
                            if rtc.rtc_id != rtc_id || rtc.seq != seq {
                                continue;
                            }
                            rtc.presented = true;
                            rtc.session.mark_presented();
                            frames.stats.rtc_presented =
                                frames.stats.rtc_presented.saturating_add(1);
                            if let Some(pending) = frames.pending.as_ref() {
                                if let Ok(jpeg) = base64::engine::general_purpose::STANDARD
                                    .decode(pending.data_b64.as_bytes())
                                {
                                    rtc.session.push_jpeg(&jpeg);
                                }
                            } else {
                                let current = active_slot.lock().expect("active sub").clone();
                                if let Some(current) = current {
                                    if let Some(instance) =
                                        active_instance(&inner, &current).await
                                    {
                                        if let Some(jpeg) =
                                            capture_tab_jpeg(&instance, &current.session_id)
                                                .await
                                        {
                                            rtc.session.push_jpeg(&jpeg);
                                        }
                                    }
                                }
                            }
                        }
                        "rtcStop" => {
                            let Some(rtc_id) = msg.get("rtcId").and_then(Value::as_str) else {
                                continue;
                            };
                            if active_rtc.as_ref().is_some_and(|rtc| rtc.rtc_id == rtc_id) {
                                stop_stream_rtc(&inner, stream_id, &mut active_rtc, &control_tx);
                            }
                        }
                        "takeControl" | "releaseControl" => {
                            let Some(tab_id) = msg.get("tabId").and_then(Value::as_str) else {
                                send_event(
                                    &control_tx,
                                    json!({ "type": "error", "code": "INVALID_ARGUMENTS", "message": format!("{kind} requires tabId") }),
                                ).await;
                                continue;
                            };
                            let controller = if kind == "takeControl" {
                                TabController::User
                            } else {
                                TabController::Agent
                            };
                            let updated = {
                                let mut state = inner.state.lock().expect("host state");
                                match state.tabs.get_mut(tab_id) {
                                    Some(tab) if matches!(tab.owner, TabOwner::Worker(_)) => {
                                        tab.controller = controller;
                                        true
                                    }
                                    _ => false,
                                }
                            };
                            if !updated {
                                send_event(
                                    &control_tx,
                                    json!({ "type": "error", "code": "TAB_NOT_FOUND", "message": "browser tab not found" }),
                                ).await;
                                continue;
                            }
                            send_tabs(&inner, &control_tx).await;
                            send_event(
                                &control_tx,
                                json!({ "type": "control", "tabId": tab_id, "controller": controller.as_str() }),
                            ).await;
                        }
                        "navigate" | "back" | "forward" | "reload" | "pointer" | "wheel" | "key" | "text" => {
                            if input_tx.try_send(msg).is_err() {
                                send_event(
                                    &control_tx,
                                    json!({ "type": "error", "code": "BUSY", "message": "browser stream input queue is full; slow down input" }),
                                ).await;
                            }
                        }
                        _ => {
                            send_event(&control_tx, json!({ "type": "error", "code": "INVALID_ARGUMENTS", "message": "unsupported browser stream message" })).await;
                        }
                    }
                }
            }
            event = host_rx.recv() => {
                match event {
                    Ok(HostEvent::Revoked) => {
                        stop_stream_rtc(&inner, stream_id, &mut active_rtc, &control_tx);
                        let _ = tokio::time::timeout(
                            Duration::from_millis(200),
                            control_tx.send(json!({ "type": "closed", "reason": "app_stopped" })),
                        ).await;
                        break;
                    }
                    Ok(HostEvent::TabClosed(id)) => {
                        let matches_active = active_slot
                            .lock()
                            .expect("active sub")
                            .as_ref()
                            .is_some_and(|sub| sub.tab_id == id);
                        if matches_active {
                            *active_slot.lock().expect("active sub") = None;
                            frames.reset_subscription();
                            stop_stream_rtc(&inner, stream_id, &mut active_rtc, &control_tx);
                        }
                        send_event(&control_tx, json!({ "type": "closed", "tabId": id })).await;
                        send_tabs(&inner, &control_tx).await;
                    }
                    Ok(HostEvent::TabsChanged) | Ok(HostEvent::TabUpdated(_)) => {
                        send_tabs(&inner, &control_tx).await;
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            event = cdp_rx.recv() => {
                match event {
                    Ok(event) => {
                        if event.method != "Page.screencastFrame" {
                            continue;
                        }
                        let Some(current) = active_slot.lock().expect("active sub").clone() else { continue };
                        if event.instance != current.instance {
                            continue;
                        }
                        if let Some(sid) = event.session_id.as_deref() {
                            if sid != current.session_id {
                                continue;
                            }
                        }
                        let frame_session = event
                            .params
                            .get("sessionId")
                            .and_then(|value| value.as_u64().or_else(|| value.as_i64().and_then(|n| u64::try_from(n).ok())));
                        if let Some(frame_session) = frame_session {
                            if let Some(instance) = active_instance(&inner, &current).await {
                                let cdp = instance.cdp.clone();
                                let session = current.session_id.clone();
                                tokio::spawn(async move {
                                    let _ = cdp.call(Some(&session), "Page.screencastFrameAck", json!({ "sessionId": frame_session })).await;
                                });
                            }
                        }
                        if !current.visible {
                            continue;
                        }
                        let Some(data) = event.params.get("data").and_then(Value::as_str) else {
                            continue;
                        };
                        if data.is_empty() {
                            continue;
                        }
                        if let Some(rtc) = active_rtc.as_ref() {
                            if rtc.tab_id == current.tab_id && rtc.seq == current.seq {
                                if let Ok(jpeg) = base64::engine::general_purpose::STANDARD
                                    .decode(data.as_bytes())
                                {
                                    rtc.session.push_jpeg(&jpeg);
                                    frames.stats.rtc_jpeg_pushed =
                                        frames.stats.rtc_jpeg_pushed.saturating_add(1);
                                }
                                if rtc.presented {
                                    continue;
                                }
                            }
                        }
                        let metadata = frame_metadata(
                            event.params.get("metadata"),
                            current.width,
                            current.height,
                            current.dpr,
                        );
                        frames.push_frame(&current.tab_id, current.seq, metadata, data.to_string());
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            _ = async {
                if let Some(at) = wake {
                    tokio::time::sleep_until(tokio::time::Instant::from_std(at)).await;
                }
            }, if wake.is_some() => {}
        }
        let current = active_slot.lock().expect("active sub").clone();
        if let Some(active) = current.as_ref() {
            if active_rtc.as_ref().is_some_and(|rtc| rtc.presented) {
                frames.pending = None;
                frames.inflight = None;
            }
            let pump = frames.pump(active, &frame_tx, Instant::now());
            if pump.closed {
                break;
            }
            if pump.restart_profile {
                restart_after_select = true;
            }
        }
        if restart_after_select {
            restart_after_select = false;
            restart_active_screencast(&inner, &control_tx, &active_slot, &mut frames).await;
        }
    }
    worker.abort();
    drop(input_tx);
    stop_stream_rtc(&inner, stream_id, &mut active_rtc, &control_tx);
    let final_active = active_slot.lock().expect("active sub").take();
    if let Some(active) = final_active {
        frames.stats.first_frame_ms = frames
            .first_frame_at
            .map(|at| {
                at.saturating_duration_since(frames.started_at)
                    .as_millis()
                    .min(u64::MAX as u128) as u64
            })
            .unwrap_or(0);
        frames.stats.log_summary(&active.tab_id, active.seq);
        if let Some(instance) = active_instance(&inner, &active).await {
            let _ = instance
                .cdp
                .call(Some(&active.session_id), "Page.stopScreencast", json!({}))
                .await;
        }
    }
}

// ---------------------------------------------------------------------------
// Worker tool surface helpers

#[derive(Debug, Clone)]
pub(crate) struct TabSnapshot {
    pub id: String,
    pub owner: TabOwner,
    pub instance: InstanceKind,
    pub target_id: String,
    pub session_id: String,
    pub url: String,
    pub title: String,
    pub doc_version: u64,
}

fn snapshot_of(tab: &TabRecord) -> TabSnapshot {
    TabSnapshot {
        id: tab.id.clone(),
        owner: tab.owner,
        instance: tab.instance,
        target_id: tab.target_id.clone(),
        session_id: tab.session_id.clone(),
        url: tab.url.clone(),
        title: tab.title.clone(),
        doc_version: tab.doc_version,
    }
}

pub(crate) fn worker_tab(
    inner: &Arc<HostInner>,
    task_id: i64,
    tab_id: &str,
) -> Result<TabSnapshot, AppError> {
    let state = inner.state.lock().expect("host state");
    let tab = state
        .tabs
        .get(tab_id)
        .ok_or_else(|| AppError::new(codes::TAB_NOT_FOUND, "browser tab not found"))?;
    if tab.owner != TabOwner::Worker(task_id) {
        return Err(AppError::new(codes::TAB_NOT_FOUND, "browser tab not found"));
    }
    Ok(snapshot_of(tab))
}

fn require_worker_input_control(
    inner: &Arc<HostInner>,
    task_id: i64,
    tab_id: &str,
) -> Result<(), AppError> {
    let state = inner.state.lock().expect("host state");
    let tab = state
        .tabs
        .get(tab_id)
        .ok_or_else(|| AppError::new(codes::TAB_NOT_FOUND, "browser tab not found"))?;
    if tab.owner != TabOwner::Worker(task_id) {
        return Err(AppError::new(codes::TAB_NOT_FOUND, "browser tab not found"));
    }
    if tab.controller == TabController::User {
        return Err(AppError::new(
            "USER_CONTROLLING",
            "The user took control of this tab; wait until they return it.",
        ));
    }
    Ok(())
}

pub(crate) fn origin_preapproved(inner: &Arc<HostInner>, task_id: i64, url: &str) -> bool {
    let Some(origin) = origin_of(url) else {
        return url == "about:blank";
    };
    let (policy_always, persisted) = {
        let settings = inner.settings.read().expect("settings lock");
        (
            settings.browser_auto_approve_name() == "always",
            settings
                .browser_always_allow_origins
                .iter()
                .any(|allowed| allowed == &origin),
        )
    };
    if policy_always || persisted {
        return true;
    }
    inner
        .consent
        .lock()
        .expect("consent lock")
        .get(&(task_id, origin))
        .copied()
        .unwrap_or(false)
}

pub(crate) async fn worker_list(host: &Arc<BrowserHost>, task_id: i64) -> Result<Value, AppError> {
    check_instances_health(&host.inner)?;
    let tabs: Vec<Value> = {
        let state = host.inner.state.lock().expect("host state");
        let mut tabs: Vec<&TabRecord> = state
            .tabs
            .values()
            .filter(|tab| tab.owner == TabOwner::Worker(task_id))
            .collect();
        tabs.sort_by(|a, b| a.id.cmp(&b.id));
        tabs.into_iter()
            .map(|tab| {
                let approved = origin_preapproved(&host.inner, task_id, &tab.url);
                json!({
                    "tabId": tab.id,
                    "title": if approved { tab.title.clone() } else { String::new() },
                    "url": if approved { tab.url.clone() } else { String::new() },
                })
            })
            .collect()
    };
    Ok(json!({ "tabs": tabs }))
}

pub(crate) async fn worker_create(
    host: &Arc<BrowserHost>,
    task_id: i64,
    url: Option<String>,
) -> Result<Value, AppError> {
    let url = match url {
        Some(url) => Some(validate_navigation_url(&url, None)?),
        None => None,
    };
    create_tab_inner(&host.inner, TabOwner::Worker(task_id), url).await
}

pub(crate) async fn worker_close(
    host: &Arc<BrowserHost>,
    task_id: i64,
    tab_id: &str,
) -> Result<Value, AppError> {
    delete_tab_inner(&host.inner, tab_id, Some(TabOwner::Worker(task_id))).await
}

pub(crate) async fn refresh_worker_tab(
    host: &Arc<BrowserHost>,
    task_id: i64,
    tab_id: &str,
) -> Result<TabSnapshot, AppError> {
    let snap = worker_tab(&host.inner, task_id, tab_id)?;
    let instance = {
        let state = host.inner.state.lock().expect("host state");
        state.instances.get(&snap.instance).cloned()
    };
    let Some(instance) = instance else {
        return Err(AppError::new(BROWSER_EXITED, "browser is not running"));
    };
    let info = instance
        .cdp
        .call(
            None,
            "Target.getTargetInfo",
            json!({ "targetId": snap.target_id }),
        )
        .await
        .map_err(|error| {
            AppError::new(
                codes::TAB_NOT_FOUND,
                format!("browser tab is gone: {}", error.message),
            )
        })?;
    let target = info.get("targetInfo").cloned().unwrap_or(Value::Null);
    let url = target
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or(&snap.url)
        .to_string();
    let title = target
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or(&snap.title)
        .to_string();
    let mut state = host.inner.state.lock().expect("host state");
    let Some(tab) = state.tabs.get_mut(tab_id) else {
        return Err(AppError::new(codes::TAB_NOT_FOUND, "browser tab not found"));
    };
    if tab.owner != TabOwner::Worker(task_id) || tab.target_id != snap.target_id {
        return Err(AppError::new(codes::TAB_NOT_FOUND, "browser tab not found"));
    }
    if tab.url != url {
        tab.url = url.clone();
        tab.doc_version = tab.doc_version.wrapping_add(1);
        tab.refs.clear();
    }
    tab.title = title.clone();
    Ok(snapshot_of(tab))
}

pub(crate) async fn worker_navigate(
    host: &Arc<BrowserHost>,
    task_id: i64,
    tab_id: &str,
    raw_url: &str,
) -> Result<Value, AppError> {
    require_worker_input_control(&host.inner, task_id, tab_id)?;
    let snap = worker_tab(&host.inner, task_id, tab_id)?;
    let instance = {
        let state = host.inner.state.lock().expect("host state");
        state
            .instances
            .get(&snap.instance)
            .cloned()
            .ok_or_else(|| AppError::new(BROWSER_EXITED, "browser is not running"))?
    };
    let url = validate_navigation_url(raw_url, Some(instance.cdp.port()))?;
    let result = instance
        .cdp
        .call(
            Some(&snap.session_id),
            "Page.navigate",
            json!({ "url": url }),
        )
        .await
        .map_err(|error| {
            AppError::new(
                codes::TAB_NOT_FOUND,
                format!("navigation failed: {}", error.message),
            )
        })?;
    if let Some(error_text) = result
        .get("errorText")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
    {
        return Err(AppError::new(
            codes::VALIDATION,
            format!("navigation failed: {error_text}"),
        ));
    }
    {
        let mut state = host.inner.state.lock().expect("host state");
        if let Some(tab) = state.tabs.get_mut(tab_id) {
            tab.url = url.clone();
            tab.doc_version = tab.doc_version.wrapping_add(1);
            tab.refs.clear();
            let id = tab.id.clone();
            drop(state);
            let _ = host.inner.host_events.send(HostEvent::TabUpdated(id));
        }
    }
    let _ = &snap;
    Ok(json!({ "tabId": tab_id, "url": url }))
}

pub(crate) async fn worker_snapshot(
    host: &Arc<BrowserHost>,
    task_id: i64,
    tab_id: &str,
) -> Result<Value, AppError> {
    let snap = worker_tab(&host.inner, task_id, tab_id)?;
    let instance = {
        let state = host.inner.state.lock().expect("host state");
        state
            .instances
            .get(&snap.instance)
            .cloned()
            .ok_or_else(|| AppError::new(BROWSER_EXITED, "browser is not running"))?
    };
    let _ = instance
        .cdp
        .call(Some(&snap.session_id), "Accessibility.enable", json!({}))
        .await;
    let tree = instance
        .cdp
        .call(
            Some(&snap.session_id),
            "Accessibility.getFullAXTree",
            json!({}),
        )
        .await
        .map_err(|error| {
            AppError::new(
                codes::TAB_NOT_FOUND,
                format!("snapshot failed: {}", error.message),
            )
        })?;
    let nodes = tree
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut lines: Vec<String> = Vec::new();
    let mut refs: HashMap<String, u64> = HashMap::new();
    let mut ref_counter = 0usize;
    let mut chars = 0usize;
    for node in nodes {
        if lines.len() >= 300 || chars >= 20_000 {
            break;
        }
        if node
            .get("ignored")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        let role = node
            .get("role")
            .and_then(|role| role.get("value"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let name = node
            .get("name")
            .and_then(|name| name.get("value"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if matches!(role, "none" | "generic" | "RootWebArea" | "InlineTextBox") {
            if role == "InlineTextBox"
                && !name.is_empty()
                && lines.last().is_some_and(|line| line == name)
            {
                continue;
            }
            if role != "InlineTextBox" {
                continue;
            }
        }
        let interactive = matches!(
            role,
            "button"
                | "link"
                | "textbox"
                | "searchbox"
                | "checkbox"
                | "radio"
                | "combobox"
                | "listbox"
                | "menuitem"
                | "tab"
                | "switch"
                | "slider"
        );
        if role == "textbox" || role == "searchbox" {
            // Do not expose password field values.
        }
        let backend = node.get("backendDOMNodeId").and_then(Value::as_u64);
        let line = if interactive {
            if let Some(backend) = backend {
                if let Some(ref_id) = node.get("nodeId").and_then(Value::as_str).map(|_| {
                    ref_counter += 1;
                    let ref_id = format!("e{ref_counter}");
                    refs.insert(ref_id.clone(), backend);
                    ref_id
                }) {
                    format!("[{ref_id}] {role} \"{name}\"")
                } else {
                    format!("{role} \"{name}\"")
                }
            } else {
                format!("{role} \"{name}\"")
            }
        } else if name.is_empty() {
            continue;
        } else {
            format!("{role} \"{name}\"")
        };
        let line = line.chars().take(240).collect::<String>();
        if chars + line.len() > 20_000 {
            break;
        }
        chars += line.len() + 1;
        lines.push(line);
    }
    let document = format!("{}:{}", snap.id, snap.doc_version);
    {
        let mut state = host.inner.state.lock().expect("host state");
        let Some(tab) = state.tabs.get_mut(tab_id) else {
            return Err(AppError::new(codes::TAB_NOT_FOUND, "browser tab not found"));
        };
        if tab.owner != TabOwner::Worker(task_id) || tab.doc_version != snap.doc_version {
            return Err(AppError::new(
                codes::STALE_REF,
                "the page changed while snapshotting; take a new snapshot",
            ));
        }
        tab.refs = refs.clone();
        tab.last_ref_seq = ref_counter as u64;
    }
    let text = if lines.is_empty() {
        "(no accessible text)".to_string()
    } else {
        lines.join("\n")
    };
    Ok(json!({
        "tabId": tab_id,
        "document": document,
        "text": text,
        "refs": refs.len(),
    }))
}

fn resolve_ref(
    host: &Arc<BrowserHost>,
    task_id: i64,
    tab_id: &str,
    document: Option<&str>,
    reference: &str,
) -> Result<(TabSnapshot, u64), AppError> {
    let state = host.inner.state.lock().expect("host state");
    let tab = state
        .tabs
        .get(tab_id)
        .ok_or_else(|| AppError::new(codes::TAB_NOT_FOUND, "browser tab not found"))?;
    if tab.owner != TabOwner::Worker(task_id) {
        return Err(AppError::new(codes::TAB_NOT_FOUND, "browser tab not found"));
    }
    let expected_document = format!("{}:{}", tab.id, tab.doc_version);
    if let Some(document) = document {
        if document != expected_document {
            return Err(AppError::new(
                codes::STALE_REF,
                "element reference is stale after navigation or a newer snapshot; call snapshot again",
            ));
        }
    }
    let backend = tab.refs.get(reference).copied().ok_or_else(|| {
        AppError::new(
            codes::STALE_REF,
            "element reference is unknown or stale; call snapshot again",
        )
    })?;
    Ok((snapshot_of(tab), backend))
}

async fn element_rect(
    instance: &Arc<Instance>,
    session: &str,
    backend_node_id: u64,
) -> Result<(f64, f64), AppError> {
    let resolved = instance
        .cdp
        .call(
            Some(session),
            "DOM.resolveNode",
            json!({ "backendNodeId": backend_node_id }),
        )
        .await
        .map_err(|error| {
            AppError::new(
                codes::STALE_REF,
                format!("element is no longer available: {}", error.message),
            )
        })?;
    let object_id = resolved
        .get("object")
        .and_then(|object| object.get("objectId"))
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::new(codes::STALE_REF, "element is no longer available"))?
        .to_string();
    let evaluated = instance
        .cdp
        .call(
            Some(session),
            "Runtime.callFunctionOn",
            json!({
                "objectId": object_id,
                "functionDeclaration": "function(){ this.scrollIntoView({block:'center',inline:'center'}); const r=this.getBoundingClientRect(); return JSON.stringify({x:r.left+r.width/2,y:r.top+r.height/2,w:r.width,h:r.height}); }",
                "returnByValue": true,
            }),
        )
        .await
        .map_err(|error| AppError::new(codes::SERVICE_FAILED, format!("resolve element position: {}", error.message)))?;
    let raw = evaluated
        .get("result")
        .and_then(|result| result.get("value"))
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::new(codes::STALE_REF, "element has no layout box"))?;
    let rect: Value = serde_json::from_str(raw)
        .map_err(|_| AppError::new(codes::STALE_REF, "element has no layout box"))?;
    let x = rect.get("x").and_then(Value::as_f64).unwrap_or(0.0);
    let y = rect.get("y").and_then(Value::as_f64).unwrap_or(0.0);
    let w = rect.get("w").and_then(Value::as_f64).unwrap_or(0.0);
    let h = rect.get("h").and_then(Value::as_f64).unwrap_or(0.0);
    if !(w > 0.0 && h > 0.0) {
        return Err(AppError::new(codes::VALIDATION, "element is not visible"));
    }
    Ok((x, y))
}

pub(crate) async fn worker_click_ref(
    host: &Arc<BrowserHost>,
    task_id: i64,
    tab_id: &str,
    document: Option<&str>,
    reference: &str,
) -> Result<Value, AppError> {
    require_worker_input_control(&host.inner, task_id, tab_id)?;
    let (snap, backend) = resolve_ref(host, task_id, tab_id, document, reference)?;
    let instance = {
        let state = host.inner.state.lock().expect("host state");
        state
            .instances
            .get(&snap.instance)
            .cloned()
            .ok_or_else(|| AppError::new(codes::BROWSER_EXITED, "browser is not running"))?
    };
    let (x, y) = element_rect(&instance, &snap.session_id, backend).await?;
    for event in ["mousePressed", "mouseReleased"] {
        instance
            .cdp
            .call(
                Some(&snap.session_id),
                "Input.dispatchMouseEvent",
                json!({
                    "type": event,
                    "x": x,
                    "y": y,
                    "button": "left",
                    "buttons": if event == "mousePressed" { 1 } else { 0 },
                    "clickCount": 1,
                }),
            )
            .await
            .map_err(|error| AppError::new(codes::SERVICE_FAILED, error.message))?;
    }
    Ok(json!({ "ok": true, "tabId": tab_id, "ref": reference }))
}

pub(crate) async fn worker_type_ref(
    host: &Arc<BrowserHost>,
    task_id: i64,
    tab_id: &str,
    document: Option<&str>,
    reference: &str,
    text: &str,
    submit: bool,
) -> Result<Value, AppError> {
    require_worker_input_control(&host.inner, task_id, tab_id)?;
    if text.len() > 16_384 {
        return Err(AppError::new(codes::VALIDATION, "text is too long"));
    }
    let (snap, backend) = resolve_ref(host, task_id, tab_id, document, reference)?;
    let instance = {
        let state = host.inner.state.lock().expect("host state");
        state
            .instances
            .get(&snap.instance)
            .cloned()
            .ok_or_else(|| AppError::new(BROWSER_EXITED, "browser is not running"))?
    };
    let resolved = instance
        .cdp
        .call(
            Some(&snap.session_id),
            "DOM.resolveNode",
            json!({ "backendNodeId": backend }),
        )
        .await
        .map_err(|error| {
            AppError::new(
                codes::STALE_REF,
                format!("element is no longer available: {}", error.message),
            )
        })?;
    let object_id = resolved
        .get("object")
        .and_then(|object| object.get("objectId"))
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::new(codes::STALE_REF, "element is no longer available"))?
        .to_string();
    let _ = instance
        .cdp
        .call(
            Some(&snap.session_id),
            "Runtime.callFunctionOn",
            json!({
                "objectId": object_id,
                "functionDeclaration": "function(){ this.focus(); if (typeof this.select === 'function' && (this.tagName === 'INPUT' || this.tagName === 'TEXTAREA')) { try { this.select(); } catch (e) {} } return true; }",
                "returnByValue": true,
            }),
        )
        .await;
    if !text.is_empty() {
        instance
            .cdp
            .call(
                Some(&snap.session_id),
                "Input.insertText",
                json!({ "text": text }),
            )
            .await
            .map_err(|error| AppError::new(codes::SERVICE_FAILED, error.message))?;
    }
    if submit {
        for phase in ["keyDown", "keyUp"] {
            let mut params = json!({
                "type": phase,
                "key": "Enter",
                "code": "Enter",
                "windowsVirtualKeyCode": 13,
                "nativeVirtualKeyCode": 13,
            });
            if phase == "keyDown" {
                params["text"] = json!("\r");
            }
            let _ = instance
                .cdp
                .call(Some(&snap.session_id), "Input.dispatchKeyEvent", params)
                .await;
        }
    }
    Ok(json!({ "ok": true, "tabId": tab_id, "ref": reference, "submitted": submit }))
}

pub(crate) async fn worker_screenshot(
    host: &Arc<BrowserHost>,
    task_id: i64,
    tab_id: &str,
) -> Result<String, AppError> {
    let snap = worker_tab(&host.inner, task_id, tab_id)?;
    let instance = {
        let state = host.inner.state.lock().expect("host state");
        state
            .instances
            .get(&snap.instance)
            .cloned()
            .ok_or_else(|| AppError::new(BROWSER_EXITED, "browser is not running"))?
    };
    let shot = instance
        .cdp
        .call(
            Some(&snap.session_id),
            "Page.captureScreenshot",
            json!({ "format": "png", "captureBeyondViewport": false }),
        )
        .await
        .map_err(|error| {
            AppError::new(
                codes::SERVICE_FAILED,
                format!("screenshot failed: {}", error.message),
            )
        })?;
    let data = shot
        .get("data")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::new(codes::SERVICE_FAILED, "browser returned no screenshot data"))?
        .to_string();
    if data.len() > 8 * 1024 * 1024 {
        return Err(AppError::new(
            codes::PAYLOAD_TOO_LARGE,
            "screenshot exceeds the size limit",
        ));
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use std::io::{Read as _, Write as _};

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xgrass-browser-host-{label}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fixture_server() -> u16 {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buffer = [0u8; 4096];
                let _ = stream.read(&mut buffer);
                let body = r#"<!doctype html><html><head><meta charset="utf-8"><title>state</title></head><body><h1 id="h">state fixture</h1><script>
const p = new URLSearchParams(location.search);
if (p.get('set') !== null) { localStorage.setItem('k', p.get('set')); document.cookie = 'ck=' + p.get('set') + '; path=/'; }
document.getElementById('h').textContent = 'LS=' + (localStorage.getItem('k') || '') + ';CK=' + document.cookie;
</script></body></html>"#;
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        port
    }

    async fn snapshot_until(
        host: &Arc<BrowserHost>,
        task_id: i64,
        tab_id: &str,
        needle: &str,
    ) -> String {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut last = String::new();
        loop {
            if let Ok(value) = worker_snapshot(host, task_id, tab_id).await {
                last = value
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if last.contains(needle) {
                    return last;
                }
            }
            if tokio::time::Instant::now() >= deadline {
                panic!("snapshot never contained {needle:?}; last={last:?}");
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    }

    #[tokio::test]
    #[ignore = "needs a locally installed Microsoft Edge or Google Chrome"]
    async fn real_engine_worker_persistence_shared_accounts_and_isolated_temp_mode() {
        let root = temp_dir("worker-state");
        let data_dir = root.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let resolution = resolve_browser_executable(Some(&data_dir), None);
        if resolution.executable.is_none() {
            eprintln!("no local browser engine: {:?}", resolution.reason);
            let _ = std::fs::remove_dir_all(root);
            return;
        }
        let port = fixture_server();
        let base = format!("http://127.0.0.1:{port}/page.html");
        let db = Db::open(&data_dir.join("xgrass.db")).unwrap();
        let settings = Arc::new(RwLock::new(Settings {
            browser_enabled: Some(true),
            browser_headless: Some(true),
            browser_persist_login: Some(true),
            ..Settings::default()
        }));
        let (events, _) = broadcast::channel(64);
        let approvals: crate::chat::ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let host = BrowserHost::new(&data_dir, settings.clone(), db.clone(), events, approvals);
        let inner = host.inner();

        // Task 1 logs in (localStorage + cookie) in the shared persistent profile.
        let t1 = create_tab_inner(&inner, TabOwner::Worker(1), None)
            .await
            .unwrap();
        let t1_id = t1["id"].as_str().unwrap().to_string();
        worker_navigate(&host, 1, &t1_id, &format!("{base}?set=token1"))
            .await
            .unwrap();
        let text = snapshot_until(&host, 1, &t1_id, "LS=token1").await;
        assert!(text.contains("LS=token1"), "{text}");
        release_worker_task(&inner, 1).await;
        assert!(worker_tab(&inner, 1, &t1_id).is_err());
        assert_eq!(host.active_worker_tasks(), 0);

        // Task 2 (later, after the worker instance was stopped) reuses the
        // native persisted login without any per-task profile copy.
        let t2 = create_tab_inner(&inner, TabOwner::Worker(2), None)
            .await
            .unwrap();
        let t2_id = t2["id"].as_str().unwrap().to_string();
        worker_navigate(&host, 2, &t2_id, &base).await.unwrap();
        snapshot_until(&host, 2, &t2_id, "LS=token1").await;

        // Task 3 is concurrent and shares the same account/storage; cap 2.
        let t3 = create_tab_inner(&inner, TabOwner::Worker(3), None)
            .await
            .unwrap();
        let t3_id = t3["id"].as_str().unwrap().to_string();
        let busy = create_tab_inner(&inner, TabOwner::Worker(4), None)
            .await
            .unwrap_err();
        assert_eq!(busy.code, crate::browser::BROWSER_BUSY);
        worker_navigate(&host, 3, &t3_id, &base).await.unwrap();
        snapshot_until(&host, 3, &t3_id, "LS=token1").await;
        // Task 2 logs in as another account; task 3 sees the shared change.
        worker_navigate(&host, 2, &t2_id, &format!("{base}?set=token2"))
            .await
            .unwrap();
        snapshot_until(&host, 2, &t2_id, "LS=token2").await;
        worker_navigate(&host, 3, &t3_id, &format!("{base}?set=token2"))
            .await
            .unwrap();
        snapshot_until(&host, 3, &t3_id, "LS=token2").await;
        // Guessing another task's tab id is invisible.
        let err = worker_navigate(&host, 3, &t2_id, &base).await.unwrap_err();
        assert_eq!(err.code, codes::TAB_NOT_FOUND);
        release_worker_task(&inner, 3).await;
        release_worker_task(&inner, 2).await;
        assert_eq!(host.active_worker_tasks(), 0);

        // Turn persistence off: each task gets an isolated temporary context.
        host.switch_persist_mode(false).await.unwrap();
        settings.write().unwrap().browser_persist_login = Some(false);
        let t4 = create_tab_inner(&inner, TabOwner::Worker(4), None)
            .await
            .unwrap();
        let t4_id = t4["id"].as_str().unwrap().to_string();
        worker_navigate(&host, 4, &t4_id, &format!("{base}?set=temp4"))
            .await
            .unwrap();
        snapshot_until(&host, 4, &t4_id, "LS=temp4").await;
        release_worker_task(&inner, 4).await;
        let t5 = create_tab_inner(&inner, TabOwner::Worker(5), None)
            .await
            .unwrap();
        let t5_id = t5["id"].as_str().unwrap().to_string();
        worker_navigate(&host, 5, &t5_id, &base).await.unwrap();
        let isolated = snapshot_until(&host, 5, &t5_id, "LS=;").await;
        assert!(
            !isolated.contains("temp4") && !isolated.contains("token2"),
            "{isolated}"
        );

        release_worker_task(&inner, 5).await;
        // Re-enabling opens the original persistent worker profile again; the
        // temporary context data never leaked into it.
        host.switch_persist_mode(true).await.unwrap();
        settings.write().unwrap().browser_persist_login = Some(true);
        let t6 = create_tab_inner(&inner, TabOwner::Worker(6), None)
            .await
            .unwrap();
        let t6_id = t6["id"].as_str().unwrap().to_string();
        worker_navigate(&host, 6, &t6_id, &base).await.unwrap();
        snapshot_until(&host, 6, &t6_id, "LS=token2").await;
        release_worker_task(&inner, 6).await;

        // Clearing worker data requires idle state and removes the saved
        // profile without touching the separate user profile.
        let user_dir = data_dir.join("runtime").join("browser-user-profile");
        std::fs::create_dir_all(&user_dir).unwrap();
        std::fs::write(user_dir.join("keep-user.txt"), b"user").unwrap();
        host.clear_worker_profile().await.unwrap();
        assert!(!data_dir.join("runtime").join("browser-profile").exists());
        assert!(user_dir.join("keep-user.txt").is_file());

        host.shutdown_async().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn origin_consent_prompts_denies_caches_allows_always_and_cancels() {
        use crate::chat::ApprovalDecision;
        let root = temp_dir("consent");
        let data_dir = root.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let db = Db::open(&data_dir.join("xgrass.db")).unwrap();
        let settings = Arc::new(RwLock::new(Settings {
            browser_enabled: Some(true),
            browser_auto_approve: Some("ask".into()),
            ..Settings::default()
        }));
        let (events, mut event_rx) = broadcast::channel::<ChatEvent>(64);
        let approvals: crate::chat::ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let host = BrowserHost::new(&data_dir, settings.clone(), db.clone(), events, approvals);
        let inner = host.inner();

        // Ask -> Deny; the decision is remembered and no second prompt is sent.
        let wait_inner = inner.clone();
        let waiter = tokio::spawn(async move {
            ensure_origin_consent(&wait_inner, 5, "task-5", "https://a.test", None).await
        });
        let request_id = loop {
            match event_rx.recv().await.unwrap() {
                ChatEvent::ApprovalAsk {
                    request_id,
                    permissions,
                    ..
                } => {
                    assert_eq!(permissions, "https://a.test");
                    break request_id;
                }
                _ => continue,
            }
        };
        let sender = inner
            .approvals
            .lock()
            .unwrap()
            .remove(&request_id)
            .expect("pending approval sender");
        sender.send(ApprovalDecision::Deny).unwrap();
        let denied = waiter.await.unwrap().unwrap_err();
        assert_eq!(denied.error.unwrap().code, "USER_DENIED");
        let cached = ensure_origin_consent(&inner, 5, "task-5", "https://a.test", None).await;
        assert!(cached.is_err());
        assert!(
            event_rx.try_recv().is_err(),
            "denial is cached per task/origin"
        );

        // Ask -> Always persists the origin for all tasks.
        let wait_inner = inner.clone();
        let waiter = tokio::spawn(async move {
            ensure_origin_consent(&wait_inner, 5, "task-5", "https://b.test", None).await
        });
        let request_id = loop {
            match event_rx.recv().await.unwrap() {
                ChatEvent::ApprovalAsk {
                    request_id,
                    permissions,
                    ..
                } => {
                    assert_eq!(permissions, "https://b.test");
                    break request_id;
                }
                _ => continue,
            }
        };
        let sender = inner
            .approvals
            .lock()
            .unwrap()
            .remove(&request_id)
            .expect("pending approval sender");
        sender.send(ApprovalDecision::Always).unwrap();
        waiter.await.unwrap().unwrap();
        assert_eq!(
            settings.read().unwrap().browser_always_allow_origins,
            vec!["https://b.test".to_string()]
        );
        assert!(db
            .load_settings()
            .unwrap()
            .browser_always_allow_origins
            .contains(&"https://b.test".to_string()));
        // Another task is allowed without a prompt because of persisted allow list.
        ensure_origin_consent(&inner, 6, "task-6", "https://b.test", None)
            .await
            .unwrap();
        assert!(event_rx.try_recv().is_err());

        // fail_pending_for denies a waiting prompt immediately.
        let wait_inner = inner.clone();
        let waiter = tokio::spawn(async move {
            ensure_origin_consent(&wait_inner, 7, "task-7", "https://c.test", None).await
        });
        let _request_id = loop {
            if let Ok(ChatEvent::ApprovalAsk { request_id, .. }) = event_rx.recv().await {
                break request_id;
            }
        };
        host.fail_pending_for(7);
        let cancelled = waiter.await.unwrap().unwrap_err();
        assert_eq!(cancelled.error.unwrap().code, "USER_DENIED");
        let _ = std::fs::remove_dir_all(root);
    }

    fn stream_pointer(event: &str, x: f64, y: f64) -> Value {
        json!({ "type": "pointer", "event": event, "x": x, "y": y, "button": "left", "seq": 1 })
    }

    fn stream_wheel(delta_x: f64, delta_y: f64, x: f64, y: f64) -> Value {
        json!({ "type": "wheel", "deltaX": delta_x, "deltaY": delta_y, "x": x, "y": y, "seq": 7 })
    }

    #[test]
    fn coalesce_stream_messages_keeps_last_move_and_sums_wheels() {
        let mut batch = Vec::new();
        for i in 0..10 {
            batch.push(stream_pointer("mouseMoved", i as f64, i as f64));
        }
        batch.push(stream_pointer("mousePressed", 10.0, 10.0));
        let merged = coalesce_stream_messages(batch);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0]["x"], 9.0);
        assert_eq!(merged[1]["event"], "mousePressed");

        let wheels = coalesce_stream_messages(vec![
            stream_wheel(1.0, 2.0, 1.0, 1.0),
            stream_wheel(3.5, -0.5, 2.0, 3.0),
            stream_wheel(-1.0, 4.0, 4.0, 5.0),
        ]);
        assert_eq!(wheels.len(), 1);
        assert_eq!(wheels[0]["deltaX"], 3.5);
        assert_eq!(wheels[0]["deltaY"], 5.5);
        assert_eq!(wheels[0]["x"], 4.0);
        assert_eq!(wheels[0]["y"], 5.0);

        let separated = coalesce_stream_messages(vec![
            stream_pointer("mouseMoved", 1.0, 1.0),
            stream_wheel(0.0, 10.0, 1.0, 1.0),
            stream_pointer("mouseMoved", 2.0, 2.0),
        ]);
        assert_eq!(separated.len(), 3);

        let released_boundary = coalesce_stream_messages(vec![
            stream_pointer("mouseMoved", 1.0, 1.0),
            stream_pointer("mousePressed", 1.0, 1.0),
            stream_pointer("mouseReleased", 1.0, 1.0),
            stream_pointer("mouseMoved", 2.0, 2.0),
            stream_pointer("mouseMoved", 3.0, 3.0),
        ]);
        assert_eq!(released_boundary.len(), 4);
        assert_eq!(released_boundary[3]["x"], 3.0);

        let quality = parse_quality(&json!({}));
        assert_eq!(quality, QualityPreset::Balanced);
        assert_eq!((quality.jpeg_quality(), quality.every_nth_frame()), (80, 1));
        assert_eq!(
            parse_quality(&json!({ "quality": "smooth" })),
            QualityPreset::Smooth
        );
        assert_eq!(QualityPreset::Smooth.every_nth_frame(), 2);
        assert_eq!(
            parse_quality(&json!({ "quality": "sharp" })).jpeg_quality(),
            92
        );
        assert_eq!(
            parse_quality(&json!({ "quality": "bogus" })),
            QualityPreset::Balanced
        );
    }

    #[tokio::test]
    #[allow(non_snake_case)]
    async fn USER_CONTROLLING_blocks_worker_input_until_user_returns_control() {
        let root = temp_dir("control");
        let data_dir = root.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let db = Db::open(&data_dir.join("xgrass.db")).unwrap();
        let settings = Arc::new(RwLock::new(Settings::default()));
        let (events, _) = broadcast::channel::<ChatEvent>(16);
        let approvals: crate::chat::ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let host = BrowserHost::new(&data_dir, settings, db, events, approvals);
        let inner = host.inner();
        let tab = |id: &str, owner: TabOwner, controller: TabController| TabRecord {
            id: id.to_string(),
            owner,
            controller,
            instance: InstanceKind::Worker,
            context_id: None,
            target_id: format!("target-{id}"),
            session_id: format!("session-{id}"),
            url: "about:blank".into(),
            title: String::new(),
            doc_version: 1,
            refs: HashMap::new(),
            last_ref_seq: 0,
        };
        {
            let mut state = inner.state.lock().expect("host state");
            state.tabs.insert(
                "tab-worker".into(),
                tab("tab-worker", TabOwner::Worker(7), TabController::Agent),
            );
            state.tabs.insert(
                "tab-user".into(),
                tab("tab-user", TabOwner::User, TabController::User),
            );
        }
        assert!(require_worker_input_control(&inner, 7, "tab-worker").is_ok());
        for (task_id, tab_id) in [(7, "tab-user"), (7, "missing"), (8, "tab-worker")] {
            let error = require_worker_input_control(&inner, task_id, tab_id).unwrap_err();
            assert_eq!(error.code, codes::TAB_NOT_FOUND);
        }
        inner
            .state
            .lock()
            .expect("host state")
            .tabs
            .get_mut("tab-worker")
            .expect("worker tab")
            .controller = TabController::User;
        let error = require_worker_input_control(&inner, 7, "tab-worker").unwrap_err();
        assert_eq!(error.code, "USER_CONTROLLING");
        assert!(error.message.contains("took control"));
        inner
            .state
            .lock()
            .expect("host state")
            .tabs
            .get_mut("tab-worker")
            .expect("worker tab")
            .controller = TabController::Agent;
        assert!(require_worker_input_control(&inner, 7, "tab-worker").is_ok());
        let json = inner
            .state
            .lock()
            .expect("host state")
            .tabs
            .get("tab-worker")
            .expect("worker tab")
            .json();
        assert_eq!(json["controller"], "agent");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn webrtc_offer_without_encoder_is_unsupported_capability() {
        assert!(
            !crate::browser_rtc::encoder_available()
                || cfg!(all(feature = "browser-webrtc", target_os = "linux"))
        );
        let caps = crate::browser_rtc::advertised_capabilities();
        assert!(caps
            .iter()
            .any(|cap| cap == crate::browser_rtc::BINARY_JPEG_CAPABILITY));
        if crate::browser_rtc::WebrtcMode::from_env() != crate::browser_rtc::WebrtcMode::Auto
            || !crate::browser_rtc::encoder_available()
        {
            assert!(!caps
                .iter()
                .any(|cap| cap == crate::browser_rtc::WEBRTC_CAPABILITY));
        }
    }

    #[test]
    fn sandbox_failure_classifier_distinguishes_namespace_denial_from_generic_zygote_crash() {
        for line in [
            "Failed to move to new namespace: PID=123, Namespace=net: Operation not permitted",
            "The SUID sandbox helper binary was found, but is not configured correctly",
            "No usable sandbox! Update your kernel or see docs",
            "chrome-sandbox: permission denied",
        ] {
            assert!(is_browser_sandbox_failure(line), "{line}");
            let (code, message) = browser_launch_error_for_stderr("exited with status 134", line)
                .expect("sandbox classification");
            assert_eq!(code, BROWSER_SANDBOX_FAILED);
            assert!(message.contains("BROWSER_SANDBOX_FAILED"), "{message}");
        }
        // Arbitrary zygote/crash output without sandbox context must stay a
        // normal process-exit error, not a sandbox hint.
        for line in [
            "zygote process exited prematurely",
            "zygote_host_impl_linux.cc(123) Check failed: 1 == 1",
            "Received signal 11 SEGV_MAPERR",
            "",
        ] {
            assert!(!is_browser_sandbox_failure(line), "{line}");
            assert!(browser_launch_error_for_stderr("exited with status 1", line).is_none());
        }
    }

    #[test]
    fn binary_frame_envelope_validates_header_bounds_and_lengths() {
        let header = json!({
            "tabId": "tab-1",
            "seq": 3,
            "frameId": 42,
            "viewportWidth": 800,
            "viewportHeight": 600,
            "dpr": 1,
            "metadata": { "deviceWidth": 800, "deviceHeight": 600 },
        });
        let jpeg = [0xff, 0xd8, 0xff, 0xe0, 1, 2, 3, 4];
        let bytes = encode_binary_frame(&header, &jpeg).expect("encoded");
        assert_eq!(bytes[0], BINARY_FRAME_VERSION);
        let header_len = u32::from_be_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]) as usize;
        assert!(header_len > 0 && header_len <= BINARY_FRAME_MAX_HEADER);
        let parsed: Value = serde_json::from_slice(&bytes[5..5 + header_len]).unwrap();
        assert_eq!(parsed["tabId"], "tab-1");
        assert_eq!(parsed["seq"], 3);
        assert_eq!(parsed["frameId"], 42);
        assert_eq!(&bytes[5 + header_len..], &jpeg);
        // Header larger than the bound is rejected.
        let huge = json!({ "tabId": "x".repeat(BINARY_FRAME_MAX_HEADER) });
        assert!(encode_binary_frame(&huge, &jpeg).is_none());
        // Base64 length estimate matches the real decoded length.
        let encoded = base64::engine::general_purpose::STANDARD.encode(&jpeg);
        assert_eq!(base64_decoded_len(&encoded), jpeg.len());
    }

    #[test]
    fn relay_budget_targets_1_6_mbps_and_caps_bursts() {
        let t0 = Instant::now();
        let mut budget = RelayBudget::new(t0);
        assert!(matches!(
            budget.try_charge(200_000, t0),
            BudgetDecision::Allow
        ));
        assert!(matches!(
            budget.try_charge(50_000, t0),
            BudgetDecision::Allow
        ));
        // Bucket empty: a new frame waits instead of bursting past 2 Mbps.
        match budget.try_charge(50_000, t0) {
            BudgetDecision::Wait(wait) => assert!(wait >= Duration::from_millis(200)),
            other => panic!("expected wait, got {other:?}"),
        }
        // Inputs larger than the bucket happen at the budget unit level here.
        assert!(matches!(
            budget.try_charge(300_000, t0),
            BudgetDecision::TooLarge
        ));
        assert!(matches!(
            budget.try_charge(100_000, t0 + Duration::from_millis(600)),
            BudgetDecision::Allow
        ));
        // Five-second window cap: 1.25 MB max even with replenished tokens.
        assert!(matches!(
            budget.try_charge(RELAY_WINDOW_MAX_BYTES, t0 + Duration::from_secs(4)),
            BudgetDecision::TooLarge
        ));
    }

    #[test]
    fn adaptive_controller_steps_down_quickly_and_recovers_after_five_seconds() {
        let t0 = Instant::now();
        let mut adaptive = AdaptiveController::new(t0);
        assert_eq!(adaptive.profile().max_width, 1280);
        assert_eq!(adaptive.profile().target_fps, 20);
        assert!(!adaptive.note_pressure(t0 + Duration::from_millis(100)));
        assert!(adaptive.note_pressure(t0 + Duration::from_millis(800)));
        assert_eq!(adaptive.profile().max_width, 960);
        assert_eq!(adaptive.profile().target_fps, 15);
        assert!(!adaptive.note_pressure(t0 + Duration::from_millis(900)));
        assert!(adaptive.note_pressure(t0 + Duration::from_secs(2)));
        assert_eq!(adaptive.profile().target_fps, 12);
        assert!(adaptive.note_pressure(t0 + Duration::from_secs(3)));
        assert_eq!(adaptive.profile().max_width, 640);
        let t4 = t0 + Duration::from_secs(4);
        assert!(!adaptive.note_ok(t4));
        assert!(!adaptive.note_ok(t4 + Duration::from_secs(3)));
        assert!(adaptive.note_ok(t4 + Duration::from_secs(5)));
        assert_eq!(adaptive.profile().max_width, 960);
        // Capture dimensions stay within 1280x720 and preserve aspect ratio.
        assert_eq!(capture_dimensions(800.0, 600.0, 1.0, 1280, 720), (800, 600));
        assert_eq!(capture_dimensions(800.0, 600.0, 2.0, 1280, 720), (960, 720));
        assert_eq!(capture_dimensions(640.0, 480.0, 1.0, 1280, 720), (640, 480));
        assert_eq!(capture_dimensions(800.0, 600.0, 1.0, 960, 540), (720, 540));
        assert_eq!(
            capture_dimensions(1600.0, 900.0, 1.0, 1280, 720),
            (1280, 720)
        );
    }

    fn test_active(binary_frames: bool, relay: bool) -> ActiveSub {
        ActiveSub {
            tab_id: "tab-1".into(),
            instance: InstanceKind::User,
            target_id: "target".into(),
            session_id: "session".into(),
            width: 800.0,
            height: 600.0,
            dpr: 1.0,
            quality: QualityPreset::Balanced,
            seq: 1,
            visible: true,
            binary_frames,
            relay,
        }
    }

    fn test_metadata() -> Value {
        json!({
            "deviceWidth": 800,
            "deviceHeight": 600,
            "pageScaleFactor": 1,
            "viewportWidth": 800,
            "viewportHeight": 600,
            "dpr": 1,
        })
    }

    #[tokio::test]
    async fn stream_frames_keeps_latest_pending_and_requires_matching_draw_ack() {
        let t0 = Instant::now();
        let active = test_active(true, false);
        let (frame_tx, mut frame_rx) = mpsc::channel::<BrowserStreamMessage>(1);
        let mut frames = StreamFrames::new(t0);
        frames.push_frame("tab-1", 1, test_metadata(), "AAAA".into());
        frames.push_frame("tab-1", 1, test_metadata(), "AAEC".into());
        assert_eq!(frames.stats.frames_replaced, 1);
        let result = frames.pump(&active, &frame_tx, t0);
        assert!(result.sent);
        match frame_rx.try_recv().expect("first frame") {
            BrowserStreamMessage::Binary(bytes) => {
                assert_eq!(bytes[0], BINARY_FRAME_VERSION);
                let header_len =
                    u32::from_be_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]) as usize;
                let header: Value = serde_json::from_slice(&bytes[5..5 + header_len]).unwrap();
                // Only the latest pending frame (frameId 2) is encoded.
                assert_eq!(header["frameId"], 2);
                assert_eq!(header["seq"], 1);
            }
            _ => panic!("expected binary frame"),
        }
        // While one frame is in flight, newer frames replace the pending slot
        // and are not sent until the matching draw ack arrives.
        frames.push_frame("tab-1", 1, test_metadata(), "AAAA".into());
        frames.push_frame("tab-1", 1, test_metadata(), "AAEC".into());
        assert!(
            !frames
                .pump(&active, &frame_tx, t0 + Duration::from_millis(60))
                .sent
        );
        assert!(frame_rx.try_recv().is_err());
        // A late ack from an older subscription must not clear the in-flight frame.
        assert!(frames
            .acknowledge(2, 3, t0 + Duration::from_millis(70))
            .is_none());
        assert!(frames.inflight.is_some());
        // Matching ack clears it; the latest pending frame goes out.
        assert!(frames
            .acknowledge(1, 3, t0 + Duration::from_millis(80))
            .is_some());
        assert!(frames.inflight.is_none());
        let sent = frames.pump(&active, &frame_tx, t0 + Duration::from_millis(120));
        assert!(sent.sent);
        let BrowserStreamMessage::Binary(bytes) = frame_rx.try_recv().expect("second frame") else {
            panic!("expected binary frame");
        };
        let header_len = u32::from_be_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]) as usize;
        let header: Value = serde_json::from_slice(&bytes[5..5 + header_len]).unwrap();
        assert_eq!(header["frameId"], 4);
    }

    #[tokio::test]
    async fn stream_frames_legacy_json_is_paced_and_carries_frame_id() {
        let t0 = Instant::now();
        let active = test_active(false, false);
        let (frame_tx, mut frame_rx) = mpsc::channel::<BrowserStreamMessage>(1);
        let mut frames = StreamFrames::new(t0);
        frames.push_frame("tab-1", 1, test_metadata(), "AAAA".into());
        assert!(frames.pump(&active, &frame_tx, t0).sent);
        let BrowserStreamMessage::Json(value) = frame_rx.try_recv().expect("json frame") else {
            panic!("expected json frame");
        };
        assert_eq!(value["type"], "frame");
        assert_eq!(value["seq"], 1);
        assert_eq!(value["frameId"], 1);
        assert_eq!(value["data"], "AAAA");
        // Legacy clients have no ACK; the server time-gates at target FPS.
        frames.push_frame("tab-1", 1, test_metadata(), "AAAA".into());
        assert!(
            !frames
                .pump(&active, &frame_tx, t0 + Duration::from_millis(10))
                .sent
        );
        assert!(frames.retry_at.is_some());
        assert!(frame_rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn stream_frames_ack_timeout_recovers_and_relay_budget_skips_oversize() {
        let t0 = Instant::now();
        let active = test_active(true, false);
        let (frame_tx, mut frame_rx) = mpsc::channel::<BrowserStreamMessage>(1);
        let mut frames = StreamFrames::new(t0);
        frames.push_frame("tab-1", 1, test_metadata(), "AAAA".into());
        assert!(frames.pump(&active, &frame_tx, t0).sent);
        let _ = frame_rx.try_recv();
        frames.push_frame("tab-1", 1, test_metadata(), " AAEC".trim().into());
        let late = t0 + FRAME_ACK_TIMEOUT + Duration::from_millis(10);
        let result = frames.pump(&active, &frame_tx, late);
        assert!(!result.sent);
        assert_eq!(frames.stats.ack_timeouts, 1);
        // After timeout recovery the next fresh frame is accepted.
        frames.push_frame("tab-1", 1, test_metadata(), "AAAA".into());
        let result = frames.pump(&active, &frame_tx, late + Duration::from_millis(10));
        assert!(result.sent);
        // Lost ACK on a static page (no newer frame) requests a fresh capture.
        let mut static_frames = StreamFrames::new(t0);
        let (static_tx, mut static_rx) = mpsc::channel::<BrowserStreamMessage>(1);
        static_frames.push_frame("tab-1", 1, test_metadata(), "AAAA".into());
        assert!(static_frames.pump(&active, &static_tx, t0).sent);
        let _ = static_rx.try_recv();
        let recovered = static_frames.pump(&active, &static_tx, late);
        assert!(recovered.restart_profile);
        assert_eq!(static_frames.stats.ack_timeouts, 1);
        assert!(static_rx.try_recv().is_err());
        // Oversized relay frame is rejected (budget unit > bucket) and triggers
        // profile pressure without blocking control messages.
        let mut relay_active = test_active(true, true);
        relay_active.seq = 2;
        let mut relay_frames = StreamFrames::new(t0);
        relay_frames.adaptive.last_change = t0 - Duration::from_secs(1);
        relay_frames.budget.try_charge(200_000, t0);
        relay_frames.budget.try_charge(50_000, t0);
        relay_frames.push_frame("tab-1", 2, test_metadata(), "A".repeat(400_000));
        let (relay_tx, mut relay_rx) = mpsc::channel::<BrowserStreamMessage>(1);
        let result = relay_frames.pump(&relay_active, &relay_tx, t0);
        assert!(!result.sent);
        assert!(result.restart_profile);
        assert!(relay_frames.pending.is_none());
        assert_eq!(relay_frames.stats.frames_too_large, 1);
        assert!(relay_rx.try_recv().is_err());
        // A tiny frame with no budget left waits instead of charging or
        // dropping control messages.
        relay_frames.push_frame("tab-1", 2, test_metadata(), "AAAA".into());
        let wait_result = relay_frames.pump(&relay_active, &relay_tx, t0);
        assert!(!wait_result.sent);
        assert!(relay_frames.retry_at.is_some());
    }
}
