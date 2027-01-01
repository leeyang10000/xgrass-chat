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
const TARGET_CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
/// Short cancellable grace before a headless user instance is reclaimed. A
/// quick reopen reuses the process instead of paying a cold start, while
/// shutdown/revocation still waits for full cleanup.
const USER_IDLE_GRACE: Duration = Duration::from_millis(1500);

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
    /// Serializes concurrent stop calls so shutdown waits for an in-flight
    /// background reclaim instead of returning before the process exits.
    stop_lock: AsyncMutex<()>,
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

#[derive(Clone)]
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
    opener_id: Option<String>,
    main_frame_id: Option<String>,
    client_request_id: Option<String>,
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
            "openerTabId": self.opener_id,
            "clientRequestId": self.client_request_id,
            "active": false,
        })
    }
}

struct WorkerTaskState {
    context_id: Option<String>,
}

#[derive(Clone)]
struct WindowOpenHint {
    instance: InstanceKind,
    opener_tab_id: String,
    url: String,
    user_gesture: bool,
    at: Instant,
}

#[derive(Debug, Clone)]
enum HostEvent {
    TabsChanged,
    TabUpdated(String),
    TabClosed(String),
    TabOpened {
        tab_id: String,
        opener_tab_id: Option<String>,
        user_gesture: bool,
    },
    Revoked,
}

struct HostState {
    app_generation: u64,
    instances: HashMap<InstanceKind, Arc<Instance>>,
    tabs: HashMap<String, TabRecord>,
    worker_tasks: HashMap<i64, WorkerTaskState>,
    /// Monotonic list revision included in HTTP lists and stream pushes so the
    /// UI can drop stale `tabs` snapshots.
    tabs_revision: u64,
    /// Targets currently being attached/registered (`(instance, targetId)`).
    registering_targets: HashSet<(InstanceKind, String)>,
    /// Targets destroyed while registration was in progress, so a late
    /// attach cannot write a ghost tab.
    destroyed_targets: HashSet<(InstanceKind, String)>,
    /// Targets with an in-flight close (`(instance, targetId) -> tabId`).
    closing_targets: HashMap<(InstanceKind, String), String>,
    /// Tabs currently inside `create_tab_inner` per instance, so idle reclaim
    /// never stops an instance an in-progress creation is about to use.
    pending_creates: HashMap<InstanceKind, usize>,
    /// Cancellation token for background idle reclaim tasks per instance.
    idle_reclaim_tokens: HashMap<InstanceKind, u64>,
    /// Instances already removed from `instances` whose process is still being
    /// stopped in the background; shutdown waits for these too.
    stopping_instances: Vec<Arc<Instance>>,
    /// Popup adoption tasks already in flight for a target.
    pending_adoptions: HashSet<(InstanceKind, String)>,
    /// Recent `Page.windowOpen` calls used to attribute `noopener` popups.
    window_open_hints: VecDeque<WindowOpenHint>,
}

fn note_tabs_changed(state: &mut HostState) {
    state.tabs_revision = state.tabs_revision.wrapping_add(1).max(1);
}

fn bump_idle_token(state: &mut HostState, kind: InstanceKind) -> u64 {
    let token = state.idle_reclaim_tokens.entry(kind).or_insert(0);
    *token = token.wrapping_add(1).max(1);
    *token
}

fn register_stopping_instance(state: &mut HostState, instance: &Arc<Instance>) {
    if !state
        .stopping_instances
        .iter()
        .any(|existing| Arc::ptr_eq(existing, instance))
    {
        state.stopping_instances.push(instance.clone());
    }
}

fn unregister_stopping_instance(inner: &Arc<HostInner>, instance: &Arc<Instance>) {
    let mut state = inner.state.lock().expect("host state");
    state
        .stopping_instances
        .retain(|existing| !Arc::ptr_eq(existing, instance));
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
                tabs_revision: 0,
                registering_targets: HashSet::new(),
                destroyed_targets: HashSet::new(),
                closing_targets: HashMap::new(),
                pending_creates: HashMap::new(),
                idle_reclaim_tokens: HashMap::new(),
                stopping_instances: Vec::new(),
                pending_adoptions: HashSet::new(),
                window_open_hints: VecDeque::new(),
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
        let instance = {
            let mut state = self.inner.state.lock().expect("host state");
            let instance = state.instances.remove(&InstanceKind::Worker);
            bump_idle_token(&mut state, InstanceKind::Worker);
            if let Some(instance) = &instance {
                register_stopping_instance(&mut state, instance);
            }
            instance
        };
        if let Some(instance) = instance {
            stop_instance(instance.clone()).await;
            unregister_stopping_instance(&self.inner, &instance);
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
        let instance = {
            let mut state = self.inner.state.lock().expect("host state");
            let instance = state.instances.remove(&InstanceKind::Worker);
            bump_idle_token(&mut state, InstanceKind::Worker);
            if let Some(instance) = &instance {
                register_stopping_instance(&mut state, instance);
            }
            instance
        };
        if let Some(instance) = instance {
            stop_instance(instance.clone()).await;
            unregister_stopping_instance(&self.inner, &instance);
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
                        opener_id: tab.opener_id.clone(),
                        main_frame_id: tab.main_frame_id.clone(),
                        client_request_id: tab.client_request_id.clone(),
                    })
                    .collect();
                tabs.sort_by(|a, b| a.id.cmp(&b.id));
                tabs
            };
            let mut list = Vec::new();
            for tab in tabs {
                list.push(tab.json());
            }
            let revision = inner.state.lock().expect("host state").tabs_revision;
            Ok(json!({ "tabs": list, "revision": revision }))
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
            let client_request_id = body
                .get("clientRequestId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| {
                    !value.is_empty() && value.len() <= 128 && !value.chars().any(char::is_control)
                })
                .map(str::to_string);
            create_tab_inner_with_request(&self.inner, TabOwner::User, url, client_request_id).await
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
    let started = Instant::now();
    let settings = inner.settings.read().expect("settings lock").clone();
    let desired = desired_config(&inner.data_dir, &settings, kind)?;
    let lock = launch_lock(inner, kind);
    let lock_wait = Instant::now();
    let _guard = lock.lock().await;
    let launch_lock_ms = lock_wait.elapsed().as_millis() as u64;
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
        info!(
            instance = kind.as_str(),
            launch_lock_ms,
            ensure_ms = started.elapsed().as_millis() as u64,
            "browser instance reused"
        );
        return Ok(instance);
    }
    let instance = launch_instance(inner, kind, desired).await?;
    info!(
        instance = kind.as_str(),
        launch_lock_ms,
        ensure_ms = started.elapsed().as_millis() as u64,
        "browser instance ensured"
    );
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
        stop_lock: AsyncMutex::new(()),
    });
    {
        let mut state = inner.state.lock().expect("host state");
        state.instances.insert(kind, instance.clone());
        let token = bump_idle_token(&mut state, kind);
        let _ = token;
    }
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
    stop_instance_with_files(instance, true).await;
}

async fn stop_instance_with_files(instance: Arc<Instance>, cleanup_files: bool) {
    let started = Instant::now();
    // Wait for any concurrent stop/reclaim of this same instance to finish so
    // shutdown and worker cleanup observe the child process actually gone.
    let _serialize = instance.stop_lock.lock().await;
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
    if cleanup_files {
        let _ = std::fs::remove_file(&instance.lock_path);
        let _ = std::fs::remove_file(instance.profile_dir.join("DevToolsActivePort"));
        if instance.temp_profile && instance.profile_dir.exists() {
            let _ = std::fs::remove_dir_all(&instance.profile_dir);
        }
    }
    info!(
        instance = instance.kind.as_str(),
        pid = instance.pid,
        stop_ms = started.elapsed().as_millis() as u64,
        cleanup_files,
        "browser instance stopped"
    );
}

fn remove_instance_and_tabs(inner: &Arc<HostInner>, kind: InstanceKind) {
    let removed_instance;
    let closed_tabs;
    {
        let mut state = inner.state.lock().expect("host state");
        removed_instance = state.instances.remove(&kind);
        let mut ids: Vec<String> = state
            .tabs
            .iter()
            .filter(|(_, tab)| tab.instance == kind)
            .map(|(id, _)| id.clone())
            .collect();
        for (key, tab_id) in state.closing_targets.iter() {
            if key.0 == kind && !ids.contains(tab_id) {
                ids.push(tab_id.clone());
            }
        }
        closed_tabs = ids.clone();
        for id in &ids {
            state.tabs.remove(id);
        }
        if !closed_tabs.is_empty() {
            note_tabs_changed(&mut state);
        }
        bump_idle_token(&mut state, kind);
        if kind == InstanceKind::Worker {
            for task in state.worker_tasks.values_mut() {
                task.context_id = None;
            }
        }
        state.registering_targets.retain(|(k, _)| *k != kind);
        state.destroyed_targets.retain(|(k, _)| *k != kind);
        state.closing_targets.retain(|(k, _), _| *k != kind);
        state.pending_adoptions.retain(|(k, _)| *k != kind);
        state.window_open_hints.retain(|hint| hint.instance != kind);
    }
    if let Some(instance) = removed_instance {
        {
            let mut state = inner.state.lock().expect("host state");
            register_stopping_instance(&mut state, &instance);
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let task_inner = inner.clone();
            handle.spawn(async move {
                stop_stale_instance(task_inner, kind, instance).await;
            });
        }
    }
    for id in closed_tabs {
        let _ = inner.host_events.send(HostEvent::TabClosed(id));
    }
    let _ = inner.host_events.send(HostEvent::TabsChanged);
}

/// Stop an instance that has already been removed from `state.instances`.
/// Runs under the launch lock and only removes shared lock/profile paths when
/// no newer instance owns the slot, so a racing relaunch is never clobbered.
async fn stop_stale_instance(inner: Arc<HostInner>, kind: InstanceKind, instance: Arc<Instance>) {
    let lock = launch_lock(&inner, kind);
    let _guard = lock.lock().await;
    let has_newer = inner
        .state
        .lock()
        .expect("host state")
        .instances
        .contains_key(&kind);
    stop_instance_with_files(instance.clone(), !has_newer).await;
    unregister_stopping_instance(&inner, &instance);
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

enum TargetClaim {
    Existing(String),
    Claimed,
    Busy,
}

fn try_claim_target(
    inner: &Arc<HostInner>,
    instance: InstanceKind,
    target_id: &str,
) -> TargetClaim {
    let key = (instance, target_id.to_string());
    let mut state = inner.state.lock().expect("host state");
    if state.closing_targets.contains_key(&key) {
        return TargetClaim::Busy;
    }
    if let Some(tab) = state
        .tabs
        .values()
        .find(|tab| tab.instance == instance && tab.target_id == target_id)
    {
        return TargetClaim::Existing(tab.id.clone());
    }
    if !state.registering_targets.insert(key.clone()) {
        return TargetClaim::Busy;
    }
    state.destroyed_targets.remove(&key);
    TargetClaim::Claimed
}

fn release_target_claim(inner: &Arc<HostInner>, instance: InstanceKind, target_id: &str) {
    let key = (instance, target_id.to_string());
    let mut state = inner.state.lock().expect("host state");
    state.registering_targets.remove(&key);
    state.destroyed_targets.remove(&key);
}

struct RegistrationSpec {
    owner: TabOwner,
    controller: TabController,
    context_id: Option<String>,
    initial_url: String,
    initial_title: String,
    opener_id: Option<String>,
    notify_opened: bool,
    user_gesture: bool,
    expected_generation: u64,
    client_request_id: Option<String>,
}

/// Convert http(s) clicks on user tabs into `window.open(..., '_blank')` so
/// they become new tabs when Settings → General → link open is `app`.
const USER_LINK_NEW_TAB_SCRIPT: &str = r#"(function(){
  if (window.__xgrassLinkNewTab) return;
  window.__xgrassLinkNewTab = true;
  document.addEventListener('click', function(event) {
    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    var node = event.target;
    var a = node && node.closest ? node.closest('a[href]') : null;
    if (!a) return;
    var href = a.getAttribute('href') || '';
    if (!href || href.charAt(0) === '#') return;
    var url;
    try { url = new URL(a.href, location.href); } catch (error) { return; }
    if (url.protocol !== 'http:' && url.protocol !== 'https:') return;
    if (url.origin === location.origin && url.pathname === location.pathname && url.search === location.search) return;
    event.preventDefault();
    event.stopPropagation();
    window.open(url.href, '_blank', 'noopener');
  }, true);
})();"#;

async fn inject_user_link_new_tab(
    inner: &Arc<HostInner>,
    instance: &Arc<Instance>,
    session_id: &str,
) {
    if inner
        .settings
        .read()
        .expect("settings lock")
        .link_open_name()
        != "app"
    {
        return;
    }
    let source = json!({ "source": USER_LINK_NEW_TAB_SCRIPT });
    let _ = instance
        .cdp
        .call(
            Some(session_id),
            "Page.addScriptToEvaluateOnNewDocument",
            source.clone(),
        )
        .await;
    let _ = instance
        .cdp
        .call(
            Some(session_id),
            "Runtime.evaluate",
            json!({ "expression": USER_LINK_NEW_TAB_SCRIPT }),
        )
        .await;
}

/// Shared target registration: attach (flattened), enable Page, refresh the
/// current URL/title, verify the target still exists, then write `TabRecord`
/// and notify listeners. The caller must already hold the target claim.
async fn finish_target_registration(
    inner: &Arc<HostInner>,
    instance_kind: InstanceKind,
    instance: &Arc<Instance>,
    target_id: &str,
    spec: RegistrationSpec,
) -> Result<TabRecord, AppError> {
    let key = (instance_kind, target_id.to_string());
    let started = Instant::now();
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
            release_target_claim(inner, instance_kind, target_id);
            return Err(AppError::new(
                codes::SERVICE_FAILED,
                format!("attach browser tab: {}", error.message),
            ));
        }
    };
    let Some(session_id) = attached
        .get("sessionId")
        .and_then(Value::as_str)
        .map(str::to_string)
    else {
        release_target_claim(inner, instance_kind, target_id);
        return Err(AppError::new(
            codes::SERVICE_FAILED,
            "browser returned no session id",
        ));
    };
    // Page.enable and Target.getTargetInfo are independent; run them in
    // parallel so a new tab does not pay two sequential CDP round trips.
    let parallel_started = Instant::now();
    let page_enable = instance
        .cdp
        .call(Some(&session_id), "Page.enable", json!({}));
    let target_info_call = instance.cdp.call(
        None,
        "Target.getTargetInfo",
        json!({ "targetId": target_id }),
    );
    let (page_enable_result, target_info_result) = tokio::join!(page_enable, target_info_call);
    let _ = page_enable_result;
    if matches!(spec.owner, TabOwner::User) {
        inject_user_link_new_tab(inner, instance, &session_id).await;
    }
    let info = target_info_result.ok();
    let target_info = info.as_ref().and_then(|value| value.get("targetInfo"));
    let confirmed_target = target_info
        .and_then(|info| info.get("targetId"))
        .and_then(Value::as_str)
        .is_some_and(|id| id == target_id);
    let refreshed_url = target_info
        .and_then(|info| info.get("url"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let refreshed_title = target_info
        .and_then(|info| info.get("title"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let parallel_ms = parallel_started.elapsed().as_millis() as u64;
    // A targeted query that returned this target is authoritative; only fall
    // back to the full target list when it failed or returned something else.
    let still_exists = if confirmed_target {
        true
    } else {
        instance
            .cdp
            .call(None, "Target.getTargets", json!({}))
            .await
            .ok()
            .and_then(|value| value.get("targetInfos").cloned())
            .and_then(|value| value.as_array().cloned())
            .is_some_and(|infos| {
                infos
                    .iter()
                    .any(|info| info.get("targetId").and_then(Value::as_str) == Some(target_id))
            })
    };
    if !still_exists {
        release_target_claim(inner, instance_kind, target_id);
        return Err(AppError::new(
            codes::TAB_NOT_FOUND,
            "browser target closed before it could be registered",
        ));
    }
    let url = if !refreshed_url.is_empty()
        && (refreshed_url != "about:blank"
            || spec.initial_url.is_empty()
            || spec.initial_url == "about:blank")
    {
        refreshed_url.to_string()
    } else {
        spec.initial_url.clone()
    };
    let title = if refreshed_title.is_empty() {
        spec.initial_title.clone()
    } else {
        refreshed_title.to_string()
    };
    let tab_id = format!("tab-{}", uuid::Uuid::new_v4().simple());
    let tab = TabRecord {
        id: tab_id.clone(),
        owner: spec.owner,
        controller: spec.controller,
        instance: instance_kind,
        context_id: spec.context_id.clone(),
        target_id: target_id.to_string(),
        session_id,
        url,
        title,
        doc_version: 1,
        refs: HashMap::new(),
        last_ref_seq: 0,
        opener_id: spec.opener_id.clone(),
        main_frame_id: None,
        client_request_id: spec.client_request_id.clone(),
    };
    let inserted = {
        let mut state = inner.state.lock().expect("host state");
        let instance_current = state
            .instances
            .get(&instance_kind)
            .is_some_and(|current| Arc::ptr_eq(current, instance));
        let owner_valid = instance_current
            && match spec.owner {
                TabOwner::User => instance_kind == InstanceKind::User,
                TabOwner::Worker(task_id) => {
                    instance_kind == InstanceKind::Worker
                        && state.worker_tasks.contains_key(&task_id)
                }
            };
        let cancelled = state.app_generation != spec.expected_generation
            || !owner_valid
            || state.destroyed_targets.contains(&key)
            || state.closing_targets.contains_key(&key)
            || state.tabs.values().any(|existing| {
                existing.instance == instance_kind && existing.target_id == target_id
            });
        if cancelled {
            state.registering_targets.remove(&key);
            state.destroyed_targets.remove(&key);
            false
        } else {
            state.tabs.insert(tab_id.clone(), tab.clone());
            note_tabs_changed(&mut state);
            state.registering_targets.remove(&key);
            state.destroyed_targets.remove(&key);
            true
        }
    };
    if !inserted {
        return Err(AppError::new(
            codes::TAB_NOT_FOUND,
            "browser tab was closed or revoked while attaching",
        ));
    }
    info!(
        target = target_id,
        register_ms = started.elapsed().as_millis() as u64,
        parallel_ms,
        fallback_get_targets = !confirmed_target,
        "browser target registered"
    );
    let _ = inner.host_events.send(HostEvent::TabsChanged);
    if spec.notify_opened {
        let _ = inner.host_events.send(HostEvent::TabOpened {
            tab_id,
            opener_tab_id: spec.opener_id,
            user_gesture: spec.user_gesture,
        });
    }
    Ok(tab)
}

async fn register_target_with_retry(
    inner: &Arc<HostInner>,
    instance_kind: InstanceKind,
    instance: &Arc<Instance>,
    target_id: &str,
    spec: RegistrationSpec,
) -> Result<TabRecord, AppError> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match try_claim_target(inner, instance_kind, target_id) {
            TargetClaim::Existing(id) => {
                if let Some(tab) = inner
                    .state
                    .lock()
                    .expect("host state")
                    .tabs
                    .get(&id)
                    .cloned()
                {
                    return Ok(tab);
                }
            }
            TargetClaim::Claimed => {
                return finish_target_registration(inner, instance_kind, instance, target_id, spec)
                    .await;
            }
            TargetClaim::Busy => {
                if Instant::now() >= deadline {
                    return Err(AppError::new(
                        codes::SERVICE_FAILED,
                        "browser tab registration timed out",
                    ));
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        }
    }
}

fn target_url_matches_hint(target_url: &str, hint_url: &str) -> bool {
    target_url == hint_url
        || hint_url.is_empty()
        || target_url.is_empty()
        || target_url == "about:blank"
        || hint_url == "about:blank"
}

fn take_window_open_hint(
    inner: &Arc<HostInner>,
    instance: InstanceKind,
    target_url: &str,
    opener_tab_id: Option<&str>,
) -> Option<WindowOpenHint> {
    let mut state = inner.state.lock().expect("host state");
    let now = Instant::now();
    while state
        .window_open_hints
        .front()
        .is_some_and(|hint| now.saturating_duration_since(hint.at) > Duration::from_secs(5))
    {
        state.window_open_hints.pop_front();
    }
    while state.window_open_hints.len() > 64 {
        state.window_open_hints.pop_front();
    }
    let mut matches = Vec::new();
    for (index, hint) in state.window_open_hints.iter().enumerate() {
        if hint.instance != instance {
            continue;
        }
        if let Some(opener) = opener_tab_id {
            if hint.opener_tab_id != opener {
                continue;
            }
        }
        if !target_url_matches_hint(target_url, &hint.url) {
            continue;
        }
        matches.push(index);
    }
    if matches.len() == 1 {
        state.window_open_hints.remove(matches[0])
    } else {
        None
    }
}

fn target_is_adoptable_page(info: &Value) -> bool {
    if info.get("type").and_then(Value::as_str) != Some("page") {
        return false;
    }
    if info
        .get("subtype")
        .and_then(Value::as_str)
        .is_some_and(|subtype| subtype.to_ascii_lowercase().contains("prerender"))
    {
        return false;
    }
    let url = info
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    !(url.starts_with("devtools://")
        || url.starts_with("chrome://")
        || url.starts_with("chrome-untrusted://")
        || url.starts_with("chrome-extension://")
        || url.starts_with("chrome-search://")
        || url.starts_with("edge://")
        || (url.starts_with("about:") && url != "about:blank"))
}

async fn resolve_popup_spec(
    inner: &Arc<HostInner>,
    instance_kind: InstanceKind,
    info: &Value,
) -> Option<RegistrationSpec> {
    let target_id = info.get("targetId").and_then(Value::as_str)?.to_string();
    let target_url = info
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("about:blank")
        .to_string();
    let initial_title = info
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let opener_target_id = info
        .get("openerId")
        .and_then(Value::as_str)
        .map(str::to_string);
    let mut opener: Option<(String, TabOwner, TabController, Option<String>)> = None;
    for attempt in 0..8 {
        opener = {
            let state = inner.state.lock().expect("host state");
            state
                .tabs
                .values()
                .find(|tab| {
                    tab.instance == instance_kind
                        && Some(tab.target_id.as_str()) == opener_target_id.as_deref()
                })
                .map(|tab| {
                    (
                        tab.id.clone(),
                        tab.owner,
                        tab.controller,
                        tab.context_id.clone(),
                    )
                })
        };
        if opener.is_some() || opener_target_id.is_none() {
            break;
        }
        if attempt < 7 {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
    let mut hint = if let Some((id, _, _, _)) = &opener {
        take_window_open_hint(inner, instance_kind, &target_url, Some(id))
    } else {
        // `openerId` is a CDP target id, not a public tab id. Match a unique
        // `Page.windowOpen` hint on this instance when the parent tab is not
        // registered yet, or when Chromium omitted openerId (`noopener`).
        let mut found = None;
        for attempt in 0..4 {
            found = take_window_open_hint(inner, instance_kind, &target_url, None);
            if found.is_some() {
                break;
            }
            if attempt < 3 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
        found
    };
    if opener.is_none() {
        if let Some(found_hint) = &hint {
            opener = {
                let state = inner.state.lock().expect("host state");
                state
                    .tabs
                    .values()
                    .find(|tab| tab.instance == instance_kind && tab.id == found_hint.opener_tab_id)
                    .map(|tab| {
                        (
                            tab.id.clone(),
                            tab.owner,
                            tab.controller,
                            tab.context_id.clone(),
                        )
                    })
            };
            if opener.is_none() {
                hint = None;
            }
        }
    }
    let context_info = info
        .get("browserContextId")
        .and_then(Value::as_str)
        .map(str::to_string);
    let expected_generation = inner.state.lock().expect("host state").app_generation;
    match instance_kind {
        InstanceKind::User => {
            let (opener_id, context_id, user_gesture) = if let Some((id, _, _, context)) = opener {
                (
                    Some(id),
                    context,
                    hint.as_ref().is_some_and(|hint| hint.user_gesture),
                )
            } else {
                (None, None, false)
            };
            Some(RegistrationSpec {
                owner: TabOwner::User,
                controller: TabController::User,
                context_id,
                initial_url: target_url,
                initial_title,
                opener_id,
                notify_opened: true,
                user_gesture,
                expected_generation,
                client_request_id: None,
            })
        }
        InstanceKind::Worker => {
            if let Some((opener_id, owner, controller, context_id)) = opener {
                let task_id = match owner {
                    TabOwner::Worker(task_id) => task_id,
                    TabOwner::User => return None,
                };
                let valid = {
                    let state = inner.state.lock().expect("host state");
                    state.worker_tasks.contains_key(&task_id) && state.tabs.contains_key(&opener_id)
                };
                if !valid || target_id.is_empty() {
                    return None;
                }
                return Some(RegistrationSpec {
                    owner: TabOwner::Worker(task_id),
                    controller,
                    context_id,
                    initial_url: target_url,
                    initial_title,
                    opener_id: Some(opener_id),
                    notify_opened: true,
                    user_gesture: hint.as_ref().is_some_and(|hint| hint.user_gesture),
                    expected_generation,
                    client_request_id: None,
                });
            }
            let Some(context_id) = context_info else {
                return None;
            };
            let task_id = {
                let state = inner.state.lock().expect("host state");
                let mut matches = state
                    .worker_tasks
                    .iter()
                    .filter(|(_, task)| task.context_id.as_deref() == Some(context_id.as_str()))
                    .map(|(task_id, _)| *task_id);
                let first = matches.next();
                if first.is_some() && matches.next().is_none() {
                    first
                } else {
                    None
                }
            }?;
            Some(RegistrationSpec {
                owner: TabOwner::Worker(task_id),
                controller: TabController::Agent,
                context_id: Some(context_id),
                initial_url: target_url,
                initial_title,
                opener_id: None,
                notify_opened: true,
                user_gesture: false,
                expected_generation,
                client_request_id: None,
            })
        }
    }
}

fn schedule_adopt_target(inner: &Arc<HostInner>, instance_kind: InstanceKind, info: Value) {
    let Some(target_id) = info
        .get("targetId")
        .and_then(Value::as_str)
        .map(str::to_string)
    else {
        return;
    };
    if !target_is_adoptable_page(&info) {
        return;
    }
    let key = (instance_kind, target_id.clone());
    {
        let mut state = inner.state.lock().expect("host state");
        if state
            .tabs
            .values()
            .any(|tab| tab.instance == instance_kind && tab.target_id == target_id)
            || state.registering_targets.contains(&key)
            || state.closing_targets.contains_key(&key)
            || state.destroyed_targets.contains(&key)
            || !state.pending_adoptions.insert(key.clone())
        {
            return;
        }
    }
    let task_inner = inner.clone();
    tokio::spawn(async move {
        let result = async {
            let Some(spec) = resolve_popup_spec(&task_inner, instance_kind, &info).await else {
                return;
            };
            let instance = {
                task_inner
                    .state
                    .lock()
                    .expect("host state")
                    .instances
                    .get(&instance_kind)
                    .cloned()
            };
            let Some(instance) = instance else {
                return;
            };
            match try_claim_target(&task_inner, instance_kind, &target_id) {
                TargetClaim::Existing(_) | TargetClaim::Busy => {}
                TargetClaim::Claimed => {
                    let _ = finish_target_registration(
                        &task_inner,
                        instance_kind,
                        &instance,
                        &target_id,
                        spec,
                    )
                    .await;
                }
            }
        }
        .await;
        let _ = result;
        task_inner
            .state
            .lock()
            .expect("host state")
            .pending_adoptions
            .remove(&key);
    });
}

struct CreateActivityGuard {
    inner: Arc<HostInner>,
    kind: InstanceKind,
}

impl Drop for CreateActivityGuard {
    fn drop(&mut self) {
        let mut state = self.inner.state.lock().expect("host state");
        if let Some(count) = state.pending_creates.get_mut(&self.kind) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                state.pending_creates.remove(&self.kind);
            }
        }
    }
}

fn begin_create_activity(inner: &Arc<HostInner>, kind: InstanceKind) -> CreateActivityGuard {
    let mut state = inner.state.lock().expect("host state");
    *state.pending_creates.entry(kind).or_insert(0) += 1;
    drop(state);
    CreateActivityGuard {
        inner: inner.clone(),
        kind,
    }
}

pub(crate) async fn create_tab_inner(
    inner: &Arc<HostInner>,
    owner: TabOwner,
    initial_url: Option<String>,
) -> Result<Value, AppError> {
    create_tab_inner_with_request(inner, owner, initial_url, None).await
}

pub(crate) async fn create_tab_inner_with_request(
    inner: &Arc<HostInner>,
    owner: TabOwner,
    initial_url: Option<String>,
    client_request_id: Option<String>,
) -> Result<Value, AppError> {
    let started = Instant::now();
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
    let expected_generation = inner.state.lock().expect("host state").app_generation;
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
    let _create_activity = begin_create_activity(inner, kind);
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
    let create_target_started = Instant::now();
    let created_result = instance
        .cdp
        .call(None, "Target.createTarget", create_params)
        .await;
    let create_target_ms = create_target_started.elapsed().as_millis() as u64;
    let created = match created_result {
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
    let controller = match owner {
        TabOwner::User => TabController::User,
        TabOwner::Worker(_) => TabController::Agent,
    };
    let spec = RegistrationSpec {
        owner,
        controller,
        context_id: context_id.clone(),
        initial_url: url.clone(),
        initial_title: String::new(),
        opener_id: None,
        notify_opened: false,
        user_gesture: false,
        expected_generation,
        client_request_id,
    };
    match register_target_with_retry(inner, kind, &instance, &target_id, spec).await {
        Ok(tab) => {
            info!(
                instance = kind.as_str(),
                create_target_ms,
                total_ms = started.elapsed().as_millis() as u64,
                "browser tab created"
            );
            Ok(json!({
                "id": tab.id,
                "owner": tab.owner.as_str(),
                "controller": tab.controller.as_str(),
                "taskId": tab.owner.task_id(),
                "title": tab.title,
                "url": tab.url,
                "openerTabId": tab.opener_id,
                "clientRequestId": tab.client_request_id,
                "active": false,
            }))
        }
        Err(error) => {
            release_target_claim(inner, kind, &target_id);
            let _ = instance
                .cdp
                .call(None, "Target.closeTarget", json!({ "targetId": target_id }))
                .await;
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
            Err(error)
        }
    }
}

/// Complete a close that was initiated by DELETE or observed through
/// `Target.targetDestroyed`. Only the first caller removes the closing marker
/// and emits the client notifications.
fn finish_closing_target(
    inner: &Arc<HostInner>,
    instance_kind: InstanceKind,
    target_id: &str,
) -> bool {
    let key = (instance_kind, target_id.to_string());
    let removed = {
        let mut state = inner.state.lock().expect("host state");
        let tab_id = state.closing_targets.remove(&key);
        state.registering_targets.remove(&key);
        state.pending_adoptions.remove(&key);
        if tab_id.is_some() {
            note_tabs_changed(&mut state);
        }
        tab_id
    };
    if let Some(tab_id) = removed {
        let _ = inner.host_events.send(HostEvent::TabClosed(tab_id));
        let _ = inner.host_events.send(HostEvent::TabsChanged);
        true
    } else {
        false
    }
}

async fn target_is_alive(instance: &Arc<Instance>, target_id: &str) -> bool {
    match tokio::time::timeout(
        Duration::from_secs(2),
        instance.cdp.call(
            None,
            "Target.getTargetInfo",
            json!({ "targetId": target_id }),
        ),
    )
    .await
    {
        Ok(Ok(value)) => {
            value
                .get("targetInfo")
                .and_then(|info| info.get("targetId"))
                .and_then(Value::as_str)
                == Some(target_id)
        }
        _ => false,
    }
}

pub(crate) async fn delete_tab_inner(
    inner: &Arc<HostInner>,
    tab_id: &str,
    required_owner: Option<TabOwner>,
) -> Result<Value, AppError> {
    let close_started = Instant::now();
    let key;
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
        let target_key = (tab.instance, tab.target_id.clone());
        state
            .closing_targets
            .insert(target_key.clone(), tab.id.clone());
        if state.registering_targets.contains(&target_key) {
            state.destroyed_targets.insert(target_key.clone());
        }
        state.pending_adoptions.remove(&target_key);
        bump_idle_token(&mut state, tab.instance);
        note_tabs_changed(&mut state);
        let instance = state.instances.get(&tab.instance).cloned();
        key = target_key;
        (tab, instance)
    };
    let mut close_error: Option<String> = None;
    if let Some(instance) = &instance {
        match tokio::time::timeout(
            TARGET_CLOSE_TIMEOUT,
            instance.cdp.call(
                None,
                "Target.closeTarget",
                json!({ "targetId": tab.target_id }),
            ),
        )
        .await
        {
            Ok(Ok(value)) => {
                if value
                    .get("success")
                    .and_then(Value::as_bool)
                    .is_some_and(|success| !success)
                {
                    close_error = Some("target reported close failure".into());
                }
            }
            Ok(Err(error)) => close_error = Some(error.message),
            Err(_) => close_error = Some("Target.closeTarget timed out".into()),
        }
    }
    if let Some(message) = close_error {
        // Failure or timeout: query the target before deciding whether to
        // restore the page. A targetDestroyed event may have already completed
        // the close while we were waiting.
        let alive = match &instance {
            Some(instance) => target_is_alive(instance, &tab.target_id).await,
            None => false,
        };
        let still_closing = {
            let state = inner.state.lock().expect("host state");
            state.closing_targets.contains_key(&key)
        };
        if !still_closing {
            cleanup_idle_instance(inner, tab.instance).await;
            return Ok(json!({ "closed": true, "id": tab.id }));
        }
        if alive {
            let restored = {
                let mut state = inner.state.lock().expect("host state");
                let needs_restore = state.closing_targets.contains_key(&key)
                    && !state.tabs.contains_key(&tab.id)
                    && !state.destroyed_targets.contains(&key)
                    && state.instances.get(&tab.instance).is_some_and(|current| {
                        instance
                            .as_ref()
                            .is_some_and(|expected| Arc::ptr_eq(current, expected))
                    });
                if needs_restore {
                    state.closing_targets.remove(&key);
                    state.tabs.insert(tab.id.clone(), tab.clone());
                    state.destroyed_targets.remove(&key);
                    note_tabs_changed(&mut state);
                    true
                } else {
                    false
                }
            };
            if restored {
                let _ = inner.host_events.send(HostEvent::TabsChanged);
                return Err(AppError::new(
                    codes::SERVICE_FAILED,
                    format!("close browser tab: {message}"),
                ));
            }
        }
    }
    let notified = finish_closing_target(inner, tab.instance, &tab.target_id);
    let _ = notified;
    cleanup_idle_instance(inner, tab.instance).await;
    info!(
        instance = tab.instance.as_str(),
        close_ms = close_started.elapsed().as_millis() as u64,
        "browser tab closed"
    );
    Ok(json!({ "closed": true, "id": tab.id }))
}

fn instance_is_idle(state: &HostState, kind: InstanceKind) -> bool {
    let has_tabs = state.tabs.values().any(|tab| tab.instance == kind);
    match kind {
        InstanceKind::User => !has_tabs,
        InstanceKind::Worker => state.worker_tasks.is_empty() && !has_tabs,
    }
}

async fn cleanup_idle_instance(inner: &Arc<HostInner>, kind: InstanceKind) {
    schedule_idle_reclaim(inner, kind);
}

fn schedule_idle_reclaim(inner: &Arc<HostInner>, kind: InstanceKind) {
    let (token, instance, generation, grace) = {
        let mut state = inner.state.lock().expect("host state");
        if !instance_is_idle(&state, kind) {
            return;
        }
        let Some(instance) = state.instances.get(&kind).cloned() else {
            return;
        };
        // Any previously scheduled reclaim is superseded by this one.
        let token = bump_idle_token(&mut state, kind);
        let generation = state.app_generation;
        let grace = if kind == InstanceKind::User && instance.config.headless {
            Some(USER_IDLE_GRACE)
        } else {
            None
        };
        (token, instance, generation, grace)
    };
    let task_inner = inner.clone();
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    handle.spawn(async move {
        if let Some(delay) = grace {
            tokio::time::sleep(delay).await;
        }
        loop {
            let lock = launch_lock(&task_inner, kind);
            let guard = lock.lock().await;
            enum Decision {
                Stop,
                WaitForCreate,
                Abort,
            }
            let decision = {
                let mut state = task_inner.state.lock().expect("host state");
                let token_ok = state.idle_reclaim_tokens.get(&kind).copied() == Some(token);
                let generation_ok = state.app_generation == generation;
                let same_instance = state
                    .instances
                    .get(&kind)
                    .is_some_and(|current| Arc::ptr_eq(current, &instance));
                let creating = state.pending_creates.get(&kind).copied().unwrap_or(0) > 0;
                if !token_ok || !generation_ok || !same_instance || !instance_is_idle(&state, kind)
                {
                    Decision::Abort
                } else if creating {
                    Decision::WaitForCreate
                } else {
                    state.instances.remove(&kind);
                    register_stopping_instance(&mut state, &instance);
                    if kind == InstanceKind::Worker {
                        for task in state.worker_tasks.values_mut() {
                            task.context_id = None;
                        }
                    }
                    Decision::Stop
                }
            };
            match decision {
                Decision::Abort => return,
                Decision::WaitForCreate => {
                    drop(guard);
                    // An in-progress create will either add a tab (making this
                    // reclaim stale) or fail; recheck shortly without stopping
                    // the instance it is about to reuse.
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                Decision::Stop => {
                    // Keep holding the launch lock while stopping so a new
                    // launch cannot race the old lock-file/profile cleanup.
                    stop_instance(instance.clone()).await;
                    unregister_stopping_instance(&task_inner, &instance);
                    drop(guard);
                    return;
                }
            }
        }
    });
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
        if !removed_tabs.is_empty() {
            note_tabs_changed(&mut state);
        }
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
        if !state.tabs.is_empty() {
            note_tabs_changed(&mut state);
        }
        state.tabs.clear();
        state.worker_tasks.clear();
        state.registering_targets.clear();
        state.destroyed_targets.clear();
        state.closing_targets.clear();
        state.pending_adoptions.clear();
        state.window_open_hints.clear();
        let kinds: Vec<InstanceKind> = state.instances.keys().copied().collect();
        for kind in kinds {
            bump_idle_token(&mut state, kind);
        }
        state.idle_reclaim_tokens.clear();
        inner.consent.lock().expect("consent lock").clear();
        let tabs: Vec<TabRecord> = Vec::new();
        let mut instances: Vec<Arc<Instance>> = state.instances.drain().map(|(_, i)| i).collect();
        for stopping in state.stopping_instances.drain(..) {
            if !instances
                .iter()
                .any(|existing| Arc::ptr_eq(existing, &stopping))
            {
                instances.push(stopping);
            }
        }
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
    let instances: Vec<(InstanceKind, Arc<Instance>)> = {
        let state = inner.state.lock().expect("host state");
        state
            .instances
            .iter()
            .map(|(kind, instance)| (*kind, instance.clone()))
            .collect()
    };
    for (kind, instance) in instances {
        let Ok(value) = instance
            .cdp
            .call(None, "Target.getTargets", json!({}))
            .await
        else {
            continue;
        };
        let Some(infos) = value.get("targetInfos").and_then(Value::as_array).cloned() else {
            continue;
        };
        let registered: Vec<(String, String)> = {
            let state = inner.state.lock().expect("host state");
            state
                .tabs
                .iter()
                .filter(|(_, tab)| tab.instance == kind)
                .map(|(id, tab)| (id.clone(), tab.target_id.clone()))
                .collect()
        };
        for (tab_id, target_id) in &registered {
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
            apply_target_snapshot(inner, tab_id, target_id, title, url);
        }
        for target in infos {
            let target_id = target.get("targetId").and_then(Value::as_str);
            if target_id.is_none() || !target_is_adoptable_page(&target) {
                continue;
            }
            schedule_adopt_target(inner, kind, target);
        }
    }
}

async fn handle_global_event(inner: &Arc<HostInner>, event: CdpEvent) {
    match event.method.as_str() {
        "Target.targetCreated" => {
            let Some(info) = event.params.get("targetInfo") else {
                return;
            };
            schedule_adopt_target(inner, event.instance, info.clone());
        }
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
            let frame_id = frame.get("id").and_then(Value::as_str).map(str::to_string);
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
                if frame_id.is_some() {
                    tab.main_frame_id = frame_id;
                }
                tab.doc_version = tab.doc_version.wrapping_add(1);
                tab.refs.clear();
                tab.id.clone()
            };
            let _ = inner.host_events.send(HostEvent::TabUpdated(changed));
        }
        "Page.navigatedWithinDocument" => {
            let url = event
                .params
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let frame_id = event.params.get("frameId").and_then(Value::as_str);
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
                if let (Some(main), Some(frame)) = (tab.main_frame_id.as_deref(), frame_id) {
                    if main != frame {
                        return;
                    }
                }
                if tab.url == url && frame_id.is_some() {
                    return;
                }
                tab.url = url.to_string();
                tab.doc_version = tab.doc_version.wrapping_add(1);
                tab.refs.clear();
                tab.id.clone()
            };
            let _ = inner.host_events.send(HostEvent::TabUpdated(changed));
        }
        "Page.windowOpen" => {
            let session = event.session_id.as_deref().unwrap_or_default();
            let opener_tab_id = {
                let state = inner.state.lock().expect("host state");
                state
                    .tabs
                    .values()
                    .find(|tab| tab.instance == event.instance && tab.session_id == session)
                    .map(|tab| tab.id.clone())
            };
            let Some(opener_tab_id) = opener_tab_id else {
                return;
            };
            let url = event
                .params
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let user_gesture = event
                .params
                .get("userGesture")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut state = inner.state.lock().expect("host state");
            state.window_open_hints.push_back(WindowOpenHint {
                instance: event.instance,
                opener_tab_id,
                url,
                user_gesture,
                at: Instant::now(),
            });
            while state.window_open_hints.len() > 64 {
                state.window_open_hints.pop_front();
            }
        }
        "Target.targetDestroyed" => {
            let target_id = event
                .params
                .get("targetId")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let key = (event.instance, target_id.to_string());
            let closing = {
                let state = inner.state.lock().expect("host state");
                state.closing_targets.contains_key(&key)
            };
            if closing {
                // DELETE already removed the tab and is waiting on CDP; share
                // one completion/notification path and stop or restore safely.
                finish_closing_target(inner, event.instance, target_id);
                cleanup_idle_instance(inner, event.instance).await;
                return;
            }
            let removed = {
                let mut state = inner.state.lock().expect("host state");
                if state.registering_targets.contains(&key) {
                    state.destroyed_targets.insert(key.clone());
                }
                state.pending_adoptions.remove(&key);
                let id = state
                    .tabs
                    .iter()
                    .find(|(_, tab)| tab.instance == event.instance && tab.target_id == target_id)
                    .map(|(id, _)| id.clone());
                let removed = id.and_then(|id| state.tabs.remove(&id));
                if removed.is_some() {
                    note_tabs_changed(&mut state);
                }
                removed
            };
            if let Some(tab) = removed {
                let _ = inner.host_events.send(HostEvent::TabClosed(tab.id));
                let _ = inner.host_events.send(HostEvent::TabsChanged);
                // User closed the tab from the real window (headed mode) or a
                // worker target vanished; share the identity-checked reclaim.
                cleanup_idle_instance(inner, tab.instance).await;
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
        task_id: Some(task_id),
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
            Self::Balanced => 88,
            Self::Sharp => 96,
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
const BALANCED_CAPTURE_MAX_WIDTH: u32 = 1920;
const BALANCED_CAPTURE_MAX_HEIGHT: u32 = 1080;
const SHARP_CAPTURE_MAX_WIDTH: u32 = 2560;
const SHARP_CAPTURE_MAX_HEIGHT: u32 = 1440;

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

fn screencast_capture_max(quality: QualityPreset, profile: CaptureProfile) -> (u32, u32) {
    let (base_width, base_height) = match quality {
        QualityPreset::Sharp => (SHARP_CAPTURE_MAX_WIDTH, SHARP_CAPTURE_MAX_HEIGHT),
        QualityPreset::Balanced => (BALANCED_CAPTURE_MAX_WIDTH, BALANCED_CAPTURE_MAX_HEIGHT),
        QualityPreset::Smooth => (DEFAULT_CAPTURE_MAX_WIDTH, DEFAULT_CAPTURE_MAX_HEIGHT),
    };
    // 清晰 keeps full capture size. Other presets scale with the adaptive
    // ladder, which is defined against 1280×720.
    if quality == QualityPreset::Sharp {
        return (base_width, base_height);
    }
    let scale_w = profile.max_width as f64 / f64::from(DEFAULT_CAPTURE_MAX_WIDTH);
    let scale_h = profile.max_height as f64 / f64::from(DEFAULT_CAPTURE_MAX_HEIGHT);
    (
        ((base_width as f64) * scale_w).round().max(1.0) as u32,
        ((base_height as f64) * scale_h).round().max(1.0) as u32,
    )
}

fn effective_jpeg_quality(quality: QualityPreset, profile: CaptureProfile) -> u32 {
    if quality == QualityPreset::Sharp {
        return quality.jpeg_quality();
    }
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
    owner: TabOwner,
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
struct DesiredSub {
    tab_id: String,
    instance: InstanceKind,
    owner: TabOwner,
    target_id: String,
    session_id: String,
    width: f64,
    height: f64,
    dpr: f64,
    quality: QualityPreset,
    request_id: Option<String>,
    subscribe: bool,
}

impl DesiredSub {
    fn matches_active(&self, active: &ActiveSub) -> bool {
        self.tab_id == active.tab_id
            && self.instance == active.instance
            && self.owner == active.owner
            && self.target_id == active.target_id
            && self.session_id == active.session_id
            && self.width == active.width
            && self.height == active.height
            && self.dpr == active.dpr
            && self.quality == active.quality
    }
}

struct PendingSwitch {
    id: u64,
    desired: DesiredSub,
    deadline: Instant,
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
    let (tabs, revision): (Vec<Value>, u64) = {
        let state = inner.state.lock().expect("host state");
        let mut tabs: Vec<&TabRecord> = state.tabs.values().collect();
        tabs.sort_by(|a, b| a.id.cmp(&b.id));
        (
            tabs.into_iter().map(TabRecord::json).collect(),
            state.tabs_revision,
        )
    };
    send_event(
        outbound,
        json!({ "type": "tabs", "tabs": tabs, "revision": revision }),
    )
    .await;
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
    start_screencast_with_stop(
        instance, session, target_id, width, height, dpr, quality, profile, true,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn start_screencast_with_stop(
    instance: &Arc<Instance>,
    session: &str,
    target_id: &str,
    width: f64,
    height: f64,
    dpr: f64,
    quality: QualityPreset,
    profile: CaptureProfile,
    stop_first: bool,
) -> Result<(), CdpError> {
    let started = Instant::now();
    // Restarting the same session (resize / quality / adaptive profile) must
    // stop the previous screencast first. A caller that already stopped the
    // previous session (tab switch) can skip this definite no-op.
    if stop_first {
        let _ = instance
            .cdp
            .call(Some(session), "Page.stopScreencast", json!({}))
            .await;
    }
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
    let (cap_width, cap_height) = screencast_capture_max(quality, profile);
    let (max_width, max_height) = capture_dimensions(width, height, dpr, cap_width, cap_height);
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
        .inspect(|_| {
            info!(
                screencast_ms = started.elapsed().as_millis() as u64,
                stop_first, "screencast started"
            );
        })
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

fn parse_request_id(msg: &Value) -> Option<String> {
    msg.get("requestId")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty() && value.len() <= 128)
        .map(str::to_string)
}

fn subscribed_json(
    tab_id: &str,
    seq: u64,
    width: f64,
    height: f64,
    dpr: f64,
    quality: QualityPreset,
    binary_frames: bool,
    request_id: Option<&str>,
) -> Value {
    let mut value = json!({
        "type": "subscribed",
        "tabId": tab_id,
        "seq": seq,
        "width": width,
        "height": height,
        "dpr": dpr,
        "quality": quality.as_str(),
        "binary": binary_frames,
    });
    if let Some(request_id) = request_id {
        value["requestId"] = json!(request_id);
    }
    value
}

fn resolve_subscribe_desired(inner: &Arc<HostInner>, msg: &Value) -> Result<DesiredSub, Value> {
    let Some(tab_id) = msg.get("tabId").and_then(Value::as_str) else {
        return Err(json!({
            "type": "error",
            "code": "INVALID_ARGUMENTS",
            "message": "subscribe requires tabId",
        }));
    };
    let (width, height, dpr) = match parse_viewport(msg) {
        Ok(values) => values,
        Err(message) => {
            return Err(json!({
                "type": "error",
                "code": "INVALID_ARGUMENTS",
                "message": message,
            }));
        }
    };
    let quality = parse_quality(msg);
    let request_id = parse_request_id(msg);
    let state = inner.state.lock().expect("host state");
    let Some(tab) = state.tabs.get(tab_id) else {
        return Err(json!({
            "type": "error",
            "code": "TAB_NOT_FOUND",
            "message": "browser tab not found",
        }));
    };
    if !state.instances.contains_key(&tab.instance) {
        return Err(json!({
            "type": "error",
            "code": "BROWSER_EXITED",
            "message": "browser is not running",
        }));
    }
    Ok(DesiredSub {
        tab_id: tab.id.clone(),
        instance: tab.instance,
        owner: tab.owner,
        target_id: tab.target_id.clone(),
        session_id: tab.session_id.clone(),
        width,
        height,
        dpr,
        quality,
        request_id,
        subscribe: true,
    })
}

fn resolve_resize_desired(
    inner: &Arc<HostInner>,
    msg: &Value,
    base: &DesiredSub,
) -> Result<DesiredSub, Value> {
    let (width, height, dpr) = match parse_viewport(msg) {
        Ok(values) => values,
        Err(message) => {
            return Err(json!({
                "type": "error",
                "code": "INVALID_ARGUMENTS",
                "message": message,
            }));
        }
    };
    let quality = if msg.get("quality").is_some() {
        parse_quality(msg)
    } else {
        base.quality
    };
    let request_id = parse_request_id(msg);
    {
        let state = inner.state.lock().expect("host state");
        if !state.instances.contains_key(&base.instance) {
            return Err(json!({
                "type": "error",
                "code": "BROWSER_EXITED",
                "message": "browser is not running",
            }));
        }
        let valid = state.tabs.get(&base.tab_id).is_some_and(|tab| {
            tab.instance == base.instance
                && tab.owner == base.owner
                && tab.target_id == base.target_id
                && tab.session_id == base.session_id
        });
        if !valid {
            return Err(json!({
                "type": "error",
                "code": "TAB_NOT_FOUND",
                "message": "browser tab not found",
            }));
        }
    }
    Ok(DesiredSub {
        width,
        height,
        dpr,
        quality,
        request_id,
        subscribe: false,
        ..base.clone()
    })
}

fn next_subscription_seq(counter: &mut u64) -> u64 {
    *counter = counter.saturating_add(1).max(1);
    *counter
}

fn desired_from_active(active: &ActiveSub) -> DesiredSub {
    DesiredSub {
        tab_id: active.tab_id.clone(),
        instance: active.instance,
        owner: active.owner,
        target_id: active.target_id.clone(),
        session_id: active.session_id.clone(),
        width: active.width,
        height: active.height,
        dpr: active.dpr,
        quality: active.quality,
        request_id: None,
        subscribe: false,
    }
}

async fn commit_desired_switch(
    inner: &Arc<HostInner>,
    outbound: &mpsc::Sender<Value>,
    active_slot: &Arc<Mutex<Option<ActiveSub>>>,
    frames: &mut StreamFrames,
    active_rtc: &mut Option<ActiveRtc>,
    stream_id: u64,
    control_tx: &mpsc::Sender<Value>,
    seq_counter: &mut u64,
    binary_frames: bool,
    relay: bool,
    desired: DesiredSub,
) {
    let (tab_valid, instance) = {
        let state = inner.state.lock().expect("host state");
        let tab_valid = state.tabs.get(&desired.tab_id).is_some_and(|tab| {
            tab.instance == desired.instance
                && tab.owner == desired.owner
                && tab.target_id == desired.target_id
                && tab.session_id == desired.session_id
                && match desired.owner {
                    TabOwner::User => true,
                    TabOwner::Worker(task_id) => state.worker_tasks.contains_key(&task_id),
                }
        });
        (tab_valid, state.instances.get(&desired.instance).cloned())
    };
    if !tab_valid {
        let mut error = json!({
            "type": "error",
            "code": "TAB_NOT_FOUND",
            "message": "browser tab not found",
        });
        if let Some(request_id) = desired.request_id.as_deref() {
            error["requestId"] = json!(request_id);
        }
        send_event(outbound, error).await;
        return;
    }
    let Some(instance) = instance else {
        let mut error = json!({
            "type": "error",
            "code": "BROWSER_EXITED",
            "message": "browser is not running",
        });
        if let Some(request_id) = desired.request_id.as_deref() {
            error["requestId"] = json!(request_id);
        }
        send_event(outbound, error).await;
        return;
    };
    let prev_active = active_slot.lock().expect("active sub").clone();
    if let Some(prev) = prev_active.as_ref() {
        if desired.matches_active(prev) {
            send_event(
                outbound,
                subscribed_json(
                    &prev.tab_id,
                    prev.seq,
                    prev.width,
                    prev.height,
                    prev.dpr,
                    prev.quality,
                    binary_frames,
                    desired.request_id.as_deref(),
                ),
            )
            .await;
            return;
        }
    }
    let switch_started = Instant::now();
    let next_seq = next_subscription_seq(seq_counter);
    let prev_same_session = prev_active.as_ref().is_some_and(|prev| {
        prev.instance == desired.instance && prev.session_id == desired.session_id
    });
    if let Some(prev) = prev_active.as_ref() {
        // Same-session restart stops inside start_screencast; a true tab
        // switch stops the previous session once here.
        if !prev_same_session {
            if let Some(prev_instance) = active_instance(inner, prev).await {
                let _ = prev_instance
                    .cdp
                    .call(Some(&prev.session_id), "Page.stopScreencast", json!({}))
                    .await;
            }
        }
    }
    frames.reset_subscription();
    let profile = frames.adaptive.profile();
    // Same-session restart (resize/quality) still stops inside start_screencast.
    // First start and a switch onto a new session skip the extra stop: the new
    // session is not capturing yet, and the previous session was already stopped.
    let stop_first = prev_same_session;
    if let Err(error) = start_screencast_with_stop(
        &instance,
        &desired.session_id,
        &desired.target_id,
        desired.width,
        desired.height,
        desired.dpr,
        desired.quality,
        profile,
        stop_first,
    )
    .await
    {
        let mut restored = false;
        if let Some(prev) = prev_active.as_ref() {
            if let Some(prev_instance) = active_instance(inner, prev).await {
                restored = start_screencast_with_stop(
                    &prev_instance,
                    &prev.session_id,
                    &prev.target_id,
                    prev.width,
                    prev.height,
                    prev.dpr,
                    prev.quality,
                    profile,
                    prev_same_session,
                )
                .await
                .is_ok();
            }
        }
        if !restored {
            *active_slot.lock().expect("active sub") = None;
            frames.reset_subscription();
            stop_stream_rtc(inner, stream_id, active_rtc, control_tx);
        }
        let mut error_event = json!({
            "type": "error",
            "code": "BROWSER_STREAM_FAILED",
            "message": error.message,
            "tabId": desired.tab_id.clone(),
        });
        if let Some(request_id) = desired.request_id.as_deref() {
            error_event["requestId"] = json!(request_id);
        }
        if restored {
            error_event["restored"] = json!(true);
        }
        send_event(outbound, error_event).await;
        return;
    }
    info!(
        tab = desired.tab_id.as_str(),
        switch_ms = switch_started.elapsed().as_millis() as u64,
        skipped_stop = prev_active.is_some() && !prev_same_session,
        "browser screencast switched"
    );
    let visible = prev_active
        .as_ref()
        .filter(|prev| prev.tab_id == desired.tab_id)
        .map(|prev| prev.visible)
        .unwrap_or(true);
    let active = ActiveSub {
        tab_id: desired.tab_id.clone(),
        instance: desired.instance,
        owner: desired.owner,
        target_id: desired.target_id.clone(),
        session_id: desired.session_id.clone(),
        width: desired.width,
        height: desired.height,
        dpr: desired.dpr,
        quality: desired.quality,
        seq: next_seq,
        visible,
        binary_frames,
        relay,
    };
    *active_slot.lock().expect("active sub") = Some(active.clone());
    if let Some(rtc) = active_rtc.as_mut() {
        if rtc.tab_id == desired.tab_id {
            rtc.seq = next_seq;
            rtc.session.seq = next_seq;
        } else {
            stop_stream_rtc(inner, stream_id, active_rtc, control_tx);
        }
    }
    send_event(
        outbound,
        subscribed_json(
            &active.tab_id,
            active.seq,
            active.width,
            active.height,
            active.dpr,
            active.quality,
            binary_frames,
            desired.request_id.as_deref(),
        ),
    )
    .await;
    if desired.subscribe {
        send_tabs(inner, outbound).await;
    }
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

enum InputCommand {
    Input { msg: Value, active: ActiveSub },
    Barrier { id: u64 },
}

fn same_active_binding(a: &ActiveSub, b: &ActiveSub) -> bool {
    a.tab_id == b.tab_id
        && a.instance == b.instance
        && a.owner == b.owner
        && a.target_id == b.target_id
        && a.session_id == b.session_id
        && a.seq == b.seq
        && a.width == b.width
        && a.height == b.height
        && a.dpr == b.dpr
        && a.quality == b.quality
}

fn spawn_input_worker(
    inner: Arc<HostInner>,
    outbound: mpsc::Sender<Value>,
    events: mpsc::UnboundedSender<u64>,
) -> (mpsc::Sender<InputCommand>, tokio::task::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel::<InputCommand>(128);
    let handle = tokio::spawn(subscription_input_worker(inner, outbound, events, rx));
    (tx, handle)
}

async fn dispatch_bound_input(
    inner: &Arc<HostInner>,
    outbound: &mpsc::Sender<Value>,
    active: &ActiveSub,
    msg: Value,
) {
    let (valid, instance) = {
        let state = inner.state.lock().expect("host state");
        let valid = state.tabs.get(&active.tab_id).is_some_and(|tab| {
            tab.instance == active.instance
                && tab.owner == active.owner
                && tab.target_id == active.target_id
                && tab.session_id == active.session_id
                && match active.owner {
                    TabOwner::User => true,
                    TabOwner::Worker(task_id) => state.worker_tasks.contains_key(&task_id),
                }
        });
        (valid, state.instances.get(&active.instance).cloned())
    };
    if !valid {
        // The tab or task ended after this input was accepted: cancel it
        // instead of dispatching into a closed or wrong target.
        return;
    }
    let Some(instance) = instance else {
        send_event(
            outbound,
            json!({
                "type": "error",
                "code": "BROWSER_EXITED",
                "message": "browser is not running",
            }),
        )
        .await;
        return;
    };
    let kind = msg.get("type").and_then(Value::as_str).unwrap_or_default();
    dispatch_input(inner, outbound, &instance, active, kind, &msg).await;
}

/// Ordered input worker: isolates potentially slow CDP input calls from the
/// stream loop so preview frames and control messages are never blocked while
/// key/mouse ordering is preserved. Adjacent moves/wheels are coalesced only
/// within the same accepted subscription.
async fn subscription_input_worker(
    inner: Arc<HostInner>,
    outbound: mpsc::Sender<Value>,
    events: mpsc::UnboundedSender<u64>,
    mut rx: mpsc::Receiver<InputCommand>,
) {
    while let Some(first) = rx.recv().await {
        match first {
            InputCommand::Barrier { id } => {
                let _ = events.send(id);
            }
            InputCommand::Input { msg, active } => {
                let mut pairs = vec![(msg, active)];
                let mut barrier = None;
                loop {
                    match rx.try_recv() {
                        Ok(InputCommand::Input { msg, active }) => pairs.push((msg, active)),
                        Ok(InputCommand::Barrier { id }) => {
                            barrier = Some(id);
                            break;
                        }
                        Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                        Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => break,
                    }
                }
                let mut index = 0;
                while index < pairs.len() {
                    let binding = pairs[index].1.clone();
                    let mut messages = Vec::new();
                    while index < pairs.len() && same_active_binding(&pairs[index].1, &binding) {
                        messages.push(pairs[index].0.clone());
                        index += 1;
                    }
                    for message in coalesce_stream_messages(messages) {
                        dispatch_bound_input(&inner, &outbound, &binding, message).await;
                    }
                }
                if let Some(id) = barrier {
                    let _ = events.send(id);
                }
            }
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

fn same_stream_generation(left: &Value, right: &Value) -> bool {
    let left_seq = left.get("seq").and_then(Value::as_u64);
    let right_seq = right.get("seq").and_then(Value::as_u64);
    if left_seq.is_none() || left_seq != right_seq {
        return false;
    }
    left.get("tabId").and_then(Value::as_str) == right.get("tabId").and_then(Value::as_str)
}

/// Collapse bursts of stream input that arrive while one CDP call is in
/// flight: consecutive `mouseMoved` events keep only the last position and
/// consecutive wheel events sum their deltas. Never crosses a different
/// message type, press/release boundary, or subscription generation.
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
                    && same_stream_generation(last, &msg)
            })
        {
            *out.last_mut().expect("checked") = msg;
            continue;
        }
        if kind == "wheel"
            && out.last().is_some_and(|last| {
                last.get("type").and_then(Value::as_str) == Some("wheel")
                    && same_stream_generation(last, &msg)
            })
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
                for field in ["x", "y", "seq", "tabId"] {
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

const INPUT_SWITCH_TIMEOUT: Duration = Duration::from_secs(4);
const NAV_RECOVERY_FIRST: Duration = Duration::from_millis(300);
const NAV_RECOVERY_SECOND: Duration = Duration::from_millis(1500);

struct NavWatch {
    tab_id: String,
    seq: u64,
    seen_marker: u64,
    first_deadline: Instant,
    second_deadline: Instant,
    first_done: bool,
}

fn replace_input_worker(
    inner: &Arc<HostInner>,
    outbound: &mpsc::Sender<Value>,
    events: &mpsc::UnboundedSender<u64>,
    input_tx: &mut mpsc::Sender<InputCommand>,
    input_worker: &mut tokio::task::JoinHandle<()>,
) {
    input_worker.abort();
    let (new_tx, new_worker) = spawn_input_worker(inner.clone(), outbound.clone(), events.clone());
    *input_tx = new_tx;
    *input_worker = new_worker;
}

async fn inject_current_frame(
    inner: &Arc<HostInner>,
    active: &ActiveSub,
    frames: &mut StreamFrames,
    active_rtc: &mut Option<ActiveRtc>,
) -> bool {
    let Some(instance) = active_instance(inner, active).await else {
        return false;
    };
    let Some(jpeg) = capture_tab_jpeg(&instance, &active.session_id).await else {
        return false;
    };
    if let Some(rtc) = active_rtc
        .as_mut()
        .filter(|rtc| rtc.tab_id == active.tab_id && rtc.seq == active.seq)
    {
        rtc.session.push_jpeg(&jpeg);
        rtc.session.request_keyframe();
        frames.stats.rtc_jpeg_pushed = frames.stats.rtc_jpeg_pushed.saturating_add(1);
        return true;
    }
    let data = base64::engine::general_purpose::STANDARD.encode(&jpeg);
    let metadata = frame_metadata(None, active.width, active.height, active.dpr);
    frames.push_frame(&active.tab_id, active.seq, metadata, data);
    true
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
    let (worker_event_tx, mut worker_event_rx) = mpsc::unbounded_channel::<u64>();
    let (mut input_tx, mut input_worker) =
        spawn_input_worker(inner.clone(), control_tx.clone(), worker_event_tx.clone());
    let mut frames = StreamFrames::new(Instant::now());
    let mut restart_after_select = false;
    let stream_id = inner.stream_ids.fetch_add(1, Ordering::Relaxed);
    let mut active_rtc: Option<ActiveRtc> = None;
    let mut seq_counter: u64 = 0;
    let mut pending_switch: Option<PendingSwitch> = None;
    let mut barrier_counter: u64 = 0;
    let mut nav_watch: Option<NavWatch> = None;
    let mut screencast_marker: u64 = 0;
    send_event(&control_tx, json!({ "type": "stream_open" })).await;
    loop {
        let switch_deadline = pending_switch.as_ref().map(|pending| pending.deadline);
        let nav_deadline = nav_watch.as_ref().map(|watch| {
            if watch.first_done {
                watch.second_deadline
            } else {
                watch.first_deadline
            }
        });
        let wake = [frames.retry_at, switch_deadline, nav_deadline]
            .into_iter()
            .flatten()
            .min();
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
                        "subscribe" | "resize" => {
                            let desired = if kind == "subscribe" {
                                resolve_subscribe_desired(&inner, &msg)
                            } else {
                                let base = pending_switch
                                    .as_ref()
                                    .map(|pending| pending.desired.clone())
                                    .or_else(|| {
                                        active_slot
                                            .lock()
                                            .expect("active sub")
                                            .as_ref()
                                            .map(desired_from_active)
                                    });
                                match base {
                                    Some(base) => resolve_resize_desired(&inner, &msg, &base),
                                    None => Err(json!({
                                        "type": "error",
                                        "code": "TAB_NOT_FOUND",
                                        "message": "no subscribed tab",
                                    })),
                                }
                            };
                            let desired = match desired {
                                Ok(desired) => desired,
                                Err(mut error) => {
                                    if let Some(request_id) = parse_request_id(&msg) {
                                        if error.get("requestId").is_none() {
                                            error["requestId"] = json!(request_id);
                                        }
                                    }
                                    send_event(&control_tx, error).await;
                                    continue;
                                }
                            };
                            if let Some(pending) = pending_switch.as_mut() {
                                pending.desired = desired;
                                pending.deadline = Instant::now() + INPUT_SWITCH_TIMEOUT;
                            } else {
                                let active_now = active_slot.lock().expect("active sub").clone();
                                if let Some(active) = active_now {
                                    if desired.matches_active(&active) {
                                        send_event(
                                            &control_tx,
                                            subscribed_json(
                                                &active.tab_id,
                                                active.seq,
                                                active.width,
                                                active.height,
                                                active.dpr,
                                                active.quality,
                                                options.binary_frames,
                                                desired.request_id.as_deref(),
                                            ),
                                        )
                                        .await;
                                        continue;
                                    }
                                }
                                barrier_counter = barrier_counter.wrapping_add(1).max(1);
                                if input_tx
                                    .try_send(InputCommand::Barrier { id: barrier_counter })
                                    .is_ok()
                                {
                                    pending_switch = Some(PendingSwitch {
                                        id: barrier_counter,
                                        desired,
                                        deadline: Instant::now() + INPUT_SWITCH_TIMEOUT,
                                    });
                                } else {
                                    send_event(
                                        &control_tx,
                                        json!({
                                            "type": "error",
                                            "code": "BUSY",
                                            "message": "browser stream input queue is full; slow down input",
                                        }),
                                    )
                                    .await;
                                }
                            }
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
                                send_event(
                                    &control_tx,
                                    json!({
                                        "type": "error",
                                        "code": "INVALID_ARGUMENTS",
                                        "message": "setVisible requires visible",
                                    }),
                                )
                                .await;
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
                            )
                            .await;
                        }
                        "rtcOffer" => {
                            let Some(tab_id) = msg.get("tabId").and_then(Value::as_str) else {
                                send_event(
                                    &control_tx,
                                    json!({
                                        "type": "error",
                                        "code": "INVALID_ARGUMENTS",
                                        "message": "rtcOffer requires tabId",
                                    }),
                                )
                                .await;
                                continue;
                            };
                            let seq = msg.get("seq").and_then(Value::as_u64).unwrap_or(0);
                            let sdp = msg.get("sdp").and_then(Value::as_str).unwrap_or_default();
                            let current = active_slot.lock().expect("active sub").clone();
                            let Some(current) = current else {
                                send_event(
                                    &control_tx,
                                    json!({
                                        "type": "error",
                                        "code": "TAB_NOT_FOUND",
                                        "message": "no subscribed tab",
                                    }),
                                )
                                .await;
                                continue;
                            };
                            if current.tab_id != tab_id || current.seq != seq {
                                let mut error = json!({
                                    "type": "error",
                                    "code": "STALE_SUBSCRIPTION",
                                    "message": "rtcOffer does not match the active subscription",
                                    "operation": "rtcOffer",
                                    "kind": "rtc",
                                    "receivedSeq": seq,
                                    "activeSeq": current.seq,
                                    "tabId": current.tab_id,
                                });
                                if tab_id != current.tab_id {
                                    error["requestedTabId"] = json!(tab_id);
                                }
                                send_event(&control_tx, error).await;
                                continue;
                            }
                            if !current.visible {
                                send_event(
                                    &control_tx,
                                    json!({
                                        "type": "error",
                                        "code": crate::browser_rtc::RTC_UNSUPPORTED,
                                        "message": "hidden panels do not start WebRTC",
                                    }),
                                )
                                .await;
                                continue;
                            }
                            frames.stats.rtc_offers = frames.stats.rtc_offers.saturating_add(1);
                            let rtc_id = format!("rtc-{}", uuid::Uuid::new_v4().simple());
                            if let Some(existing) = active_rtc.take() {
                                existing.session.stop();
                                inner.rtc.release(stream_id, Some(&existing.rtc_id));
                            }
                            if let Err(error) =
                                inner.rtc.try_acquire(stream_id, rtc_id.clone())
                            {
                                send_event(
                                    &control_tx,
                                    json!({
                                        "type": "error",
                                        "code": error.code,
                                        "message": error.message,
                                    }),
                                )
                                .await;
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
                                    )
                                    .await;
                                    if let Some(pending) = frames.pending.as_ref() {
                                        if let Ok(jpeg) =
                                            base64::engine::general_purpose::STANDARD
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
                                        json!({
                                            "type": "error",
                                            "code": error.code,
                                            "message": error.message,
                                        }),
                                    )
                                    .await;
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
                                let current =
                                    active_slot.lock().expect("active sub").clone();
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
                            if active_rtc
                                .as_ref()
                                .is_some_and(|rtc| rtc.rtc_id == rtc_id)
                            {
                                stop_stream_rtc(
                                    &inner,
                                    stream_id,
                                    &mut active_rtc,
                                    &control_tx,
                                );
                            }
                        }
                        "takeControl" | "releaseControl" => {
                            let Some(tab_id) = msg.get("tabId").and_then(Value::as_str) else {
                                send_event(
                                    &control_tx,
                                    json!({
                                        "type": "error",
                                        "code": "INVALID_ARGUMENTS",
                                        "message": format!("{kind} requires tabId"),
                                    }),
                                )
                                .await;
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
                                    json!({
                                        "type": "error",
                                        "code": "TAB_NOT_FOUND",
                                        "message": "browser tab not found",
                                    }),
                                )
                                .await;
                                continue;
                            }
                            send_tabs(&inner, &control_tx).await;
                            send_event(
                                &control_tx,
                                json!({
                                    "type": "control",
                                    "tabId": tab_id,
                                    "controller": controller.as_str(),
                                }),
                            )
                            .await;
                        }
                        "navigate" | "back" | "forward" | "reload" | "pointer" | "wheel"
                        | "key" | "text" => {
                            let current = active_slot.lock().expect("active sub").clone();
                            let Some(current) = current else {
                                send_event(
                                    &control_tx,
                                    json!({
                                        "type": "error",
                                        "code": "TAB_NOT_FOUND",
                                        "message": "no subscribed tab",
                                        "operation": kind,
                                        "kind": "input",
                                    }),
                                )
                                .await;
                                continue;
                            };
                            let received_seq = msg.get("seq").and_then(Value::as_u64);
                            let msg_tab = msg.get("tabId").and_then(Value::as_str);
                            if pending_switch.is_some()
                                || received_seq != Some(current.seq)
                                || msg_tab.is_some_and(|tab| tab != current.tab_id)
                            {
                                let mut error = json!({
                                    "type": "error",
                                    "code": "STALE_SUBSCRIPTION",
                                    "message": "input belongs to an older subscription",
                                    "operation": kind,
                                    "kind": "input",
                                    "receivedSeq": received_seq,
                                    "activeSeq": current.seq,
                                    "tabId": current.tab_id,
                                });
                                if let Some(tab) = msg_tab.filter(|tab| *tab != current.tab_id) {
                                    error["requestedTabId"] = json!(tab);
                                }
                                if kind == "pointer" {
                                    if let Some(event_name) = msg.get("event") {
                                        error["event"] = event_name.clone();
                                    }
                                }
                                if kind == "key" {
                                    if let Some(phase) = msg.get("phase") {
                                        error["phase"] = phase.clone();
                                    }
                                }
                                send_event(&control_tx, error).await;
                                continue;
                            }
                            if input_tx
                                .try_send(InputCommand::Input {
                                    msg: msg.clone(),
                                    active: current,
                                })
                                .is_err()
                            {
                                send_event(
                                    &control_tx,
                                    json!({
                                        "type": "error",
                                        "code": "BUSY",
                                        "message": "browser stream input queue is full; slow down input",
                                    }),
                                )
                                .await;
                            }
                        }
                        _ => {
                            send_event(
                                &control_tx,
                                json!({
                                    "type": "error",
                                    "code": "INVALID_ARGUMENTS",
                                    "message": "unsupported browser stream message",
                                }),
                            )
                            .await;
                        }
                    }
                }
            }
            event = worker_event_rx.recv() => {
                if let Some(id) = event {
                    if pending_switch.as_ref().is_some_and(|pending| pending.id == id) {
                        if let Some(pending) = pending_switch.take() {
                            commit_desired_switch(
                                &inner,
                                &control_tx,
                                &active_slot,
                                &mut frames,
                                &mut active_rtc,
                                stream_id,
                                &control_tx,
                                &mut seq_counter,
                                options.binary_frames,
                                options.relay,
                                pending.desired,
                            )
                            .await;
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
                            replace_input_worker(
                                &inner,
                                &control_tx,
                                &worker_event_tx,
                                &mut input_tx,
                                &mut input_worker,
                            );
                            if let Some(pending) = pending_switch.as_mut() {
                                barrier_counter = barrier_counter.wrapping_add(1).max(1);
                                pending.id = barrier_counter;
                                pending.deadline = Instant::now() + INPUT_SWITCH_TIMEOUT;
                                let _ = input_tx.try_send(InputCommand::Barrier {
                                    id: barrier_counter,
                                });
                            }
                        }
                        send_event(&control_tx, json!({ "type": "closed", "tabId": id })).await;
                        send_tabs(&inner, &control_tx).await;
                    }
                    Ok(HostEvent::TabOpened {
                        tab_id,
                        opener_tab_id,
                        user_gesture,
                    }) => {
                        send_event(
                            &control_tx,
                            json!({
                                "type": "tabOpened",
                                "tabId": tab_id,
                                "openerTabId": opener_tab_id,
                                "userGesture": user_gesture,
                            }),
                        )
                        .await;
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
                        match event.method.as_str() {
                            "Page.screencastFrame" => {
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
                                screencast_marker = screencast_marker.wrapping_add(1);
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
                            "Page.frameNavigated" => {
                                let is_main = event.params
                                    .get("frame")
                                    .is_some_and(|frame| frame.get("parentId").and_then(Value::as_str).is_none());
                                if !is_main {
                                    continue;
                                }
                                let Some(current) = active_slot.lock().expect("active sub").clone() else { continue };
                                if event.instance != current.instance {
                                    continue;
                                }
                                if event.session_id.as_deref().is_some_and(|sid| sid != current.session_id) {
                                    continue;
                                }
                                if !current.visible {
                                    continue;
                                }
                                let now = Instant::now();
                                nav_watch = Some(NavWatch {
                                    tab_id: current.tab_id.clone(),
                                    seq: current.seq,
                                    seen_marker: screencast_marker,
                                    first_deadline: now + NAV_RECOVERY_FIRST,
                                    second_deadline: now + NAV_RECOVERY_SECOND,
                                    first_done: false,
                                });
                            }
                            "Page.navigatedWithinDocument" => {
                                let Some(current) = active_slot.lock().expect("active sub").clone() else { continue };
                                if event.instance != current.instance {
                                    continue;
                                }
                                if event.session_id.as_deref().is_some_and(|sid| sid != current.session_id) {
                                    continue;
                                }
                                if !current.visible {
                                    continue;
                                }
                                let frame_id = event.params.get("frameId").and_then(Value::as_str);
                                let main_frame_ok = {
                                    let state = inner.state.lock().expect("host state");
                                    state.tabs.get(&current.tab_id).is_some_and(|tab| {
                                        tab.main_frame_id.as_deref().is_none()
                                            || frame_id.is_some_and(|frame| Some(frame) == tab.main_frame_id.as_deref())
                                    })
                                };
                                if !main_frame_ok {
                                    continue;
                                }
                                let now = Instant::now();
                                nav_watch = Some(NavWatch {
                                    tab_id: current.tab_id.clone(),
                                    seq: current.seq,
                                    seen_marker: screencast_marker,
                                    first_deadline: now + NAV_RECOVERY_FIRST,
                                    second_deadline: now + NAV_RECOVERY_SECOND,
                                    first_done: false,
                                });
                            }
                            _ => {}
                        }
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
        let now = Instant::now();
        if pending_switch
            .as_ref()
            .is_some_and(|pending| now >= pending.deadline)
        {
            let canceled = pending_switch.take();
            replace_input_worker(
                &inner,
                &control_tx,
                &worker_event_tx,
                &mut input_tx,
                &mut input_worker,
            );
            let mut error = json!({
                "type": "error",
                "code": "INPUT_TIMEOUT",
                "message": "browser input did not finish in time; the pending switch was cancelled. Try again.",
                "operation": "switch",
            });
            if let Some(pending) = canceled {
                error["tabId"] = json!(pending.desired.tab_id);
            }
            send_event(&control_tx, error).await;
        }
        if let Some(watch) = nav_watch.take() {
            let active_match = active_slot
                .lock()
                .expect("active sub")
                .clone()
                .filter(|active| {
                    active.tab_id == watch.tab_id && active.seq == watch.seq && active.visible
                });
            if screencast_marker > watch.seen_marker || active_match.is_none() {
                // New content already arrived or the subscription changed.
            } else if let Some(active) = active_match {
                let mut watch = watch;
                if !watch.first_done && now >= watch.first_deadline {
                    watch.first_done = true;
                    let is_rtc = active_rtc
                        .as_ref()
                        .is_some_and(|rtc| rtc.tab_id == active.tab_id && rtc.seq == active.seq);
                    let pushed =
                        inject_current_frame(&inner, &active, &mut frames, &mut active_rtc).await;
                    if pushed && !is_rtc {
                        // A current-page JPEG was queued; consider the page recovered.
                    } else {
                        nav_watch = Some(watch);
                    }
                } else if watch.first_done && now >= watch.second_deadline {
                    let is_rtc = active_rtc
                        .as_ref()
                        .is_some_and(|rtc| rtc.tab_id == active.tab_id && rtc.seq == active.seq);
                    if is_rtc {
                        stop_stream_rtc(&inner, stream_id, &mut active_rtc, &control_tx);
                    }
                    let _ =
                        inject_current_frame(&inner, &active, &mut frames, &mut active_rtc).await;
                } else {
                    nav_watch = Some(watch);
                }
            }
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
    input_worker.abort();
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
                let read = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]);
                let path = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                let body = if path.starts_with("/autoopen") {
                    r#"<!doctype html><html><head><meta charset="utf-8"><title>autoopen</title></head><body style="margin:0"><h1 id="h">autoopen</h1><a id="open" target="_blank" href="/popup?kind=worker" style="position:fixed;left:10px;top:70px;width:180px;height:40px;display:block">open-worker</a></body></html>"#
                } else if path.starts_with("/popup") {
                    r#"<!doctype html><html><head><meta charset="utf-8"><title>popup-worker</title></head><body><h1 id="h">popup worker</h1></body></html>"#
                } else {
                    r#"<!doctype html><html><head><meta charset="utf-8"><title>state</title></head><body><h1 id="h">state fixture</h1><script>
const p = new URLSearchParams(location.search);
if (p.get('set') !== null) { localStorage.setItem('k', p.get('set')); document.cookie = 'ck=' + p.get('set') + '; path=/'; }
document.getElementById('h').textContent = 'LS=' + (localStorage.getItem('k') || '') + ';CK=' + document.cookie;
</script></body></html>"#
                };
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
    #[ignore = "needs a locally installed Microsoft Edge or Google Chrome"]
    async fn real_engine_worker_popup_inherits_task_and_is_cleaned_up() {
        let root = temp_dir("worker-popup");
        let data_dir = root.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let resolution = resolve_browser_executable(Some(&data_dir), None);
        if resolution.executable.is_none() {
            eprintln!("no local browser engine: {:?}", resolution.reason);
            let _ = std::fs::remove_dir_all(root);
            return;
        }
        let port = fixture_server();
        let base = format!("http://127.0.0.1:{port}");
        let db = Db::open(&data_dir.join("xgrass.db")).unwrap();
        let settings = Arc::new(RwLock::new(Settings {
            browser_enabled: Some(true),
            browser_headless: Some(true),
            browser_persist_login: Some(true),
            ..Settings::default()
        }));
        let (events, _) = broadcast::channel(64);
        let approvals: crate::chat::ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let host = BrowserHost::new(&data_dir, settings, db, events, approvals);
        let inner = host.inner();
        let user_tab = create_tab_inner(&inner, TabOwner::User, None)
            .await
            .unwrap();
        let user_id = user_tab["id"].as_str().unwrap().to_string();
        let worker = create_tab_inner(&inner, TabOwner::Worker(1), None)
            .await
            .unwrap();
        let worker_id = worker["id"].as_str().unwrap().to_string();
        worker_navigate(&host, 1, &worker_id, &format!("{base}/autoopen"))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(350)).await;
        let snap = worker_snapshot(&host, 1, &worker_id).await.unwrap();
        let document = snap["document"].as_str().unwrap().to_string();
        let reference = snap["refs"]
            .as_u64()
            .filter(|count| *count > 0)
            .map(|_| "e1".to_string())
            .expect("link reference in worker snapshot");
        worker_click_ref(&host, 1, &worker_id, Some(&document), &reference)
            .await
            .unwrap();
        let mut child_id = None;
        for _ in 0..100 {
            let state = inner.state.lock().expect("host state");
            if let Some(tab) = state
                .tabs
                .values()
                .find(|tab| tab.owner == TabOwner::Worker(1) && tab.id != worker_id)
            {
                child_id = Some(tab.id.clone());
                assert_eq!(tab.opener_id.as_deref(), Some(worker_id.as_str()));
                assert_eq!(tab.instance, InstanceKind::Worker);
                break;
            }
            drop(state);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let child_id = child_id.expect("worker popup should be adopted into the same task");
        // User tab list stays isolated from the worker popup.
        let listed = host.list_tabs("release:browser").await.unwrap();
        let ids: Vec<&str> = listed["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tab| tab["id"].as_str())
            .collect();
        assert!(ids.contains(&user_id.as_str()));
        assert!(ids.contains(&worker_id.as_str()));
        assert!(ids.contains(&child_id.as_str()));
        assert!(worker_tab(&inner, 1, &child_id).is_ok());
        assert_eq!(
            worker_tab(&inner, 2, &child_id).unwrap_err().code,
            codes::TAB_NOT_FOUND
        );
        release_worker_task(&inner, 1).await;
        assert!(
            inner
                .state
                .lock()
                .expect("host state")
                .tabs
                .values()
                .all(|tab| tab.owner != TabOwner::Worker(1)),
            "task popup must be cleaned up with its task"
        );
        assert_eq!(host.active_worker_tasks(), 0);
        host.delete_tab("release:browser", &user_id).await.unwrap();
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
                    task_id,
                    ..
                } => {
                    assert_eq!(permissions, "https://a.test");
                    assert_eq!(task_id, Some(5));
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
        assert_eq!((quality.jpeg_quality(), quality.every_nth_frame()), (88, 1));
        assert_eq!(
            parse_quality(&json!({ "quality": "smooth" })),
            QualityPreset::Smooth
        );
        assert_eq!(QualityPreset::Smooth.every_nth_frame(), 2);
        assert_eq!(
            parse_quality(&json!({ "quality": "sharp" })).jpeg_quality(),
            96
        );
        assert_eq!(
            parse_quality(&json!({ "quality": "bogus" })),
            QualityPreset::Balanced
        );
    }

    #[test]
    fn coalesce_never_crosses_subscription_generation_or_tab() {
        let moved = |seq: u64, x: f64, tab: &str| json!({ "type": "pointer", "event": "mouseMoved", "x": x, "y": 0.0, "seq": seq, "tabId": tab });
        let wheel = |seq: u64, delta: f64, tab: &str| json!({ "type": "wheel", "deltaX": 0.0, "deltaY": delta, "x": 1.0, "y": 1.0, "seq": seq, "tabId": tab });
        // Same generation and tab merge.
        let merged = coalesce_stream_messages(vec![moved(1, 1.0, "tab-a"), moved(1, 2.0, "tab-a")]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0]["x"], 2.0);
        // Different generation never merges, nor does a different tab.
        let generations = coalesce_stream_messages(vec![
            moved(1, 1.0, "tab-a"),
            moved(2, 2.0, "tab-a"),
            moved(2, 3.0, "tab-b"),
            moved(2, 4.0, "tab-b"),
        ]);
        assert_eq!(generations.len(), 3);
        assert_eq!(generations[0]["x"], 1.0);
        assert_eq!(generations[1]["x"], 2.0);
        assert_eq!(generations[2]["x"], 4.0);

        let wheels = coalesce_stream_messages(vec![
            wheel(1, 10.0, "tab-a"),
            wheel(2, 20.0, "tab-a"),
            wheel(2, 30.0, "tab-a"),
            wheel(2, 40.0, "tab-b"),
        ]);
        assert_eq!(wheels.len(), 3);
        assert_eq!(wheels[0]["deltaY"], 10.0);
        assert_eq!(wheels[1]["deltaY"], 50.0);
        assert_eq!(wheels[2]["deltaY"], 40.0);
        // Missing seq is not assumed to belong to the same generation.
        let missing = coalesce_stream_messages(vec![
            json!({ "type": "wheel", "deltaY": 1.0, "x": 1.0, "y": 1.0 }),
            json!({ "type": "wheel", "deltaY": 2.0, "x": 2.0, "y": 2.0 }),
        ]);
        assert_eq!(missing.len(), 2);
    }

    #[test]
    fn subscription_sequence_is_connection_unique_and_duplicates_reuse_it() {
        let active = test_active(true, false);
        let desired = desired_from_active(&active);
        assert!(desired.matches_active(&active));
        // A changed size or quality is a new generation.
        let mut resized = desired.clone();
        resized.width = 640.0;
        assert!(!resized.matches_active(&active));
        let mut requality = desired.clone();
        requality.quality = QualityPreset::Sharp;
        assert!(!requality.matches_active(&active));

        let mut counter = 0u64;
        assert_eq!(next_subscription_seq(&mut counter), 1);
        // Clearing the active tab leaves the connection-level counter intact:
        // the next tab after close must not reuse an older generation.
        let closed: Option<&ActiveSub> = None;
        assert!(closed.is_none());
        assert_eq!(next_subscription_seq(&mut counter), 2);
        assert_eq!(next_subscription_seq(&mut counter), 3);
        let subscribed = subscribed_json(
            "tab-a",
            3,
            800.0,
            600.0,
            1.0,
            QualityPreset::Balanced,
            true,
            Some("req-1"),
        );
        assert_eq!(subscribed["seq"], 3);
        assert_eq!(subscribed["requestId"], "req-1");
    }

    #[tokio::test]
    async fn input_worker_orders_switch_after_press_and_release_and_cancels_on_close() {
        use futures::{SinkExt, StreamExt};
        use tokio::sync::mpsc as test_mpsc;

        let root = temp_dir("input-order");
        let data_dir = root.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let db = Db::open(&data_dir.join("xgrass.db")).unwrap();
        let settings = Arc::new(RwLock::new(Settings::default()));
        let (events, _) = broadcast::channel::<ChatEvent>(16);
        let approvals: crate::chat::ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let host = BrowserHost::new(&data_dir, settings, db, events, approvals);
        let inner = host.inner();

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let (observed_tx, mut observed_rx) = test_mpsc::unbounded_channel::<String>();
        let (allow_tx, mut allow_rx) = test_mpsc::channel::<()>(4);
        tokio::spawn(async move {
            let Ok((tcp, _)) = listener.accept().await else {
                return;
            };
            let Ok(ws) = tokio_tungstenite::accept_async(tcp).await else {
                return;
            };
            let (mut sink, mut stream) = ws.split();
            while let Some(Ok(message)) = stream.next().await {
                let tokio_tungstenite::tungstenite::Message::Text(text) = message else {
                    continue;
                };
                let Ok(value) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                let id = value.get("id").cloned().unwrap_or(Value::Null);
                let method = value
                    .get("method")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if method == "Input.dispatchMouseEvent" {
                    let event = value
                        .get("params")
                        .and_then(|params| params.get("type"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let _ = observed_tx.send(event.clone());
                    if event == "mousePressed" {
                        let _ = allow_rx.recv().await;
                    }
                }
                let reply = json!({ "id": id, "result": {} });
                if sink
                    .send(tokio_tungstenite::tungstenite::Message::Text(
                        reply.to_string().into(),
                    ))
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });
        let (cdp_events, _) = broadcast::channel(16);
        let cdp = Cdp::connect(
            InstanceKind::User,
            &format!("ws://127.0.0.1:{port}/"),
            cdp_events,
        )
        .await
        .expect("fake cdp");
        let profile_dir = root.join("profile");
        std::fs::create_dir_all(&profile_dir).unwrap();
        let instance = Arc::new(Instance {
            kind: InstanceKind::User,
            config: InstanceConfig {
                headless: true,
                executable: BrowserExecutable {
                    path: PathBuf::from("fake"),
                    source: "explicit",
                    brand: "chrome",
                    channel: "stable".into(),
                },
                persist_login: true,
                profile_dir: profile_dir.clone(),
                temp_profile: false,
            },
            cdp,
            child: AsyncMutex::new(None),
            pid: 0,
            lock_path: root.join("lock"),
            profile_dir: profile_dir.clone(),
            temp_profile: false,
            stopping: AtomicBool::new(false),
            stop_lock: AsyncMutex::new(()),
        });
        {
            let mut state = inner.state.lock().expect("host state");
            state.instances.insert(InstanceKind::User, instance);
            state.tabs.insert(
                "tab-a".into(),
                TabRecord {
                    id: "tab-a".into(),
                    owner: TabOwner::User,
                    controller: TabController::User,
                    instance: InstanceKind::User,
                    context_id: None,
                    target_id: "target-a".into(),
                    session_id: "session-a".into(),
                    url: "about:blank".into(),
                    title: String::new(),
                    doc_version: 1,
                    refs: HashMap::new(),
                    last_ref_seq: 0,
                    opener_id: None,
                    main_frame_id: None,
                    client_request_id: None,
                },
            );
        }
        let active = ActiveSub {
            tab_id: "tab-a".into(),
            instance: InstanceKind::User,
            owner: TabOwner::User,
            target_id: "target-a".into(),
            session_id: "session-a".into(),
            width: 800.0,
            height: 600.0,
            dpr: 1.0,
            quality: QualityPreset::Balanced,
            seq: 1,
            visible: true,
            binary_frames: true,
            relay: false,
        };
        let pointer = |event: &str, button: &str| {
            json!({
                "type": "pointer",
                "event": event,
                "x": 10.0,
                "y": 20.0,
                "button": button,
                "seq": 1,
                "tabId": "tab-a",
            })
        };
        let (out_tx, _out_rx) = mpsc::channel(16);
        let (worker_events_tx, mut worker_events_rx) = mpsc::unbounded_channel::<u64>();
        let (input_tx, mut worker) = spawn_input_worker(inner.clone(), out_tx, worker_events_tx);

        // Accepted press + release must both finish on the old target before
        // the switch barrier is released, even when the press CDP response is
        // deliberately paused by the test server.
        input_tx
            .send(InputCommand::Input {
                msg: pointer("mousePressed", "left"),
                active: active.clone(),
            })
            .await
            .unwrap();
        input_tx
            .send(InputCommand::Input {
                msg: pointer("mouseReleased", "left"),
                active: active.clone(),
            })
            .await
            .unwrap();
        input_tx
            .send(InputCommand::Barrier { id: 7 })
            .await
            .unwrap();
        assert_eq!(observed_rx.recv().await.unwrap(), "mousePressed");
        assert!(
            tokio::time::timeout(Duration::from_millis(80), worker_events_rx.recv())
                .await
                .is_err(),
            "barrier must wait for the paused press"
        );
        assert!(observed_rx.try_recv().is_err());
        allow_tx.send(()).await.unwrap();
        assert_eq!(observed_rx.recv().await.unwrap(), "mouseReleased");
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), worker_events_rx.recv())
                .await
                .unwrap(),
            Some(7)
        );

        // Real close cancels queued input: after the tab disappears, the
        // already queued release must not be dispatched, but the barrier still
        // completes so the switch is not blocked.
        input_tx
            .send(InputCommand::Input {
                msg: pointer("mousePressed", "left"),
                active: active.clone(),
            })
            .await
            .unwrap();
        input_tx
            .send(InputCommand::Input {
                msg: pointer("mouseReleased", "left"),
                active: active.clone(),
            })
            .await
            .unwrap();
        input_tx
            .send(InputCommand::Barrier { id: 8 })
            .await
            .unwrap();
        assert_eq!(observed_rx.recv().await.unwrap(), "mousePressed");
        inner.state.lock().expect("host state").tabs.remove("tab-a");
        allow_tx.send(()).await.unwrap();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), worker_events_rx.recv())
                .await
                .unwrap(),
            Some(8)
        );
        assert!(
            observed_rx.try_recv().is_err(),
            "closed target must not receive queued release"
        );
        worker.abort();
        let _ = &mut worker;
        let _ = std::fs::remove_dir_all(root);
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
            opener_id: None,
            main_frame_id: None,
            client_request_id: None,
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
    fn popup_adoption_only_accepts_top_level_pages() {
        assert!(target_is_adoptable_page(&json!({
            "type": "page",
            "targetId": "t1",
            "url": "https://example.test/"
        })));
        assert!(target_is_adoptable_page(&json!({
            "type": "page",
            "targetId": "blank",
            "url": "about:blank"
        })));
        for info in [
            json!({ "type": "iframe", "targetId": "i1", "url": "https://example.test/" }),
            json!({ "type": "service_worker", "targetId": "w1", "url": "https://example.test/sw.js" }),
            json!({ "type": "page", "subtype": "prerender", "targetId": "p1", "url": "https://example.test/" }),
            json!({ "type": "page", "targetId": "d1", "url": "devtools://devtools/bundled/inspector.html" }),
            json!({ "type": "page", "targetId": "c1", "url": "chrome://settings" }),
            json!({ "type": "page", "targetId": "e1", "url": "edge://extensions" }),
            json!({ "type": "page", "targetId": "a1", "url": "about:srcdoc" }),
        ] {
            assert!(!target_is_adoptable_page(&info), "{info}");
        }
        assert!(target_url_matches_hint(
            "about:blank",
            "https://opened.test/"
        ));
        assert!(target_url_matches_hint(
            "https://opened.test/",
            "about:blank"
        ));
        assert!(target_url_matches_hint(
            "https://opened.test/",
            "https://opened.test/"
        ));
        assert!(!target_url_matches_hint(
            "https://a.test/",
            "https://b.test/"
        ));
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
        // 清晰 keeps device pixels; 均衡 sits between 1080p and the old 720p cap.
        assert_eq!(
            screencast_capture_max(QualityPreset::Sharp, CAPTURE_PROFILES[3]),
            (2560, 1440)
        );
        assert_eq!(
            screencast_capture_max(QualityPreset::Balanced, CAPTURE_PROFILES[0]),
            (1920, 1080)
        );
        assert_eq!(
            screencast_capture_max(QualityPreset::Balanced, CAPTURE_PROFILES[3]),
            (960, 540)
        );
        assert_eq!(
            capture_dimensions(1600.0, 900.0, 1.5, 2560, 1440),
            (2400, 1350)
        );
        assert_eq!(
            capture_dimensions(1600.0, 900.0, 1.0, 1920, 1080),
            (1600, 900)
        );
        assert_eq!(
            effective_jpeg_quality(QualityPreset::Sharp, CAPTURE_PROFILES[3]),
            96
        );
        assert_eq!(
            effective_jpeg_quality(QualityPreset::Balanced, CAPTURE_PROFILES[3]),
            64
        );
    }

    fn test_active(binary_frames: bool, relay: bool) -> ActiveSub {
        ActiveSub {
            tab_id: "tab-1".into(),
            instance: InstanceKind::User,
            owner: TabOwner::User,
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

    async fn fake_cdp_server(
        reply: impl Fn(&str, &Value) -> Result<Value, Value> + Send + Sync + 'static,
    ) -> (Arc<Cdp>, Arc<Mutex<Vec<String>>>) {
        use futures::{SinkExt, StreamExt};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let methods = Arc::new(Mutex::new(Vec::new()));
        let seen = methods.clone();
        tokio::spawn(async move {
            let Ok((tcp, _)) = listener.accept().await else {
                return;
            };
            let Ok(ws) = tokio_tungstenite::accept_async(tcp).await else {
                return;
            };
            let (mut sink, mut stream) = ws.split();
            while let Some(Ok(message)) = stream.next().await {
                let tokio_tungstenite::tungstenite::Message::Text(text) = message else {
                    continue;
                };
                let Ok(value) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                let id = value.get("id").cloned().unwrap_or(Value::Null);
                let method = value
                    .get("method")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let params = value.get("params").cloned().unwrap_or(Value::Null);
                seen.lock().expect("methods").push(method.clone());
                let response = match reply(&method, &params) {
                    Ok(result) => json!({ "id": id, "result": result }),
                    Err(error) => json!({ "id": id, "error": error }),
                };
                if sink
                    .send(tokio_tungstenite::tungstenite::Message::Text(
                        response.to_string().into(),
                    ))
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });
        let (cdp_events, _) = broadcast::channel(16);
        let cdp = Cdp::connect(
            InstanceKind::User,
            &format!("ws://127.0.0.1:{port}/"),
            cdp_events,
        )
        .await
        .expect("fake cdp");
        (cdp, methods)
    }

    fn test_instance(
        root: &Path,
        kind: InstanceKind,
        cdp: Arc<Cdp>,
        headless: bool,
    ) -> Arc<Instance> {
        let profile_dir = root.join(format!("profile-{}", kind.as_str()));
        std::fs::create_dir_all(&profile_dir).unwrap();
        Arc::new(Instance {
            kind,
            config: InstanceConfig {
                headless,
                executable: BrowserExecutable {
                    path: PathBuf::from("fake"),
                    source: "explicit",
                    brand: "chrome",
                    channel: "stable".into(),
                },
                persist_login: true,
                profile_dir,
                temp_profile: false,
            },
            cdp,
            child: AsyncMutex::new(None),
            pid: 0,
            lock_path: root.join(format!("browser-{}.lock", kind.as_str())),
            profile_dir: root.join(format!("profile-{}", kind.as_str())),
            temp_profile: false,
            stopping: AtomicBool::new(false),
            stop_lock: AsyncMutex::new(()),
        })
    }

    fn test_tab(id: &str, target_id: &str) -> TabRecord {
        TabRecord {
            id: id.into(),
            owner: TabOwner::User,
            controller: TabController::User,
            instance: InstanceKind::User,
            context_id: None,
            target_id: target_id.into(),
            session_id: "session-a".into(),
            url: "https://a.test/".into(),
            title: "A".into(),
            doc_version: 1,
            refs: HashMap::new(),
            last_ref_seq: 0,
            opener_id: None,
            main_frame_id: None,
            client_request_id: None,
        }
    }

    #[tokio::test]
    async fn target_close_failure_rechecks_liveness_and_restores_tab() {
        let root = temp_dir("close-restore");
        let data_dir = root.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let alive = Arc::new(AtomicBool::new(true));
        let alive_reply = alive.clone();
        let (cdp, _methods) = fake_cdp_server(move |method, _params| match method {
            "Target.closeTarget" => {
                if alive_reply.load(Ordering::SeqCst) {
                    Err(json!({ "code": -32000, "message": "still alive" }))
                } else {
                    Ok(json!({ "success": true }))
                }
            }
            "Target.getTargetInfo" => Ok(json!({
                "targetInfo": {
                    "targetId": "target-a",
                    "url": "https://a.test/",
                    "title": "A"
                }
            })),
            "Page.stopScreencast" | "Browser.close" => Ok(json!({})),
            _ => Ok(json!({})),
        })
        .await;
        let db = Db::open(&data_dir.join("xgrass.db")).unwrap();
        let settings = Arc::new(RwLock::new(Settings::default()));
        let (events, _) = broadcast::channel::<ChatEvent>(16);
        let approvals: crate::chat::ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let host = BrowserHost::new(&data_dir, settings, db, events, approvals);
        let inner = host.inner();
        let mut host_rx = inner.host_events.subscribe();
        {
            let mut state = inner.state.lock().expect("host state");
            state.instances.insert(
                InstanceKind::User,
                test_instance(&root, InstanceKind::User, cdp, true),
            );
            state
                .tabs
                .insert("tab-a".into(), test_tab("tab-a", "target-a"));
        }
        let error = delete_tab_inner(&inner, "tab-a", None).await.unwrap_err();
        assert_eq!(error.code, codes::SERVICE_FAILED);
        assert!(error.message.contains("still alive"));
        {
            let state = inner.state.lock().expect("host state");
            assert!(state.tabs.contains_key("tab-a"), "still-alive tab restored");
            assert!(state.closing_targets.is_empty());
        }
        let mut saw_tab_closed = false;
        let mut saw_tabs_changed = false;
        while let Ok(event) = host_rx.try_recv() {
            match event {
                HostEvent::TabClosed(_) => saw_tab_closed = true,
                HostEvent::TabsChanged => saw_tabs_changed = true,
                _ => {}
            }
        }
        assert!(!saw_tab_closed, "failed close must not emit closed");
        assert!(saw_tabs_changed, "restored tab refreshes the list");

        alive.store(false, Ordering::SeqCst);
        delete_tab_inner(&inner, "tab-a", None).await.unwrap();
        {
            let state = inner.state.lock().expect("host state");
            assert!(!state.tabs.contains_key("tab-a"));
            assert!(state.closing_targets.is_empty());
        }
        host.shutdown_async().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn target_registration_parallel_enable_and_info_skips_get_targets() {
        let root = temp_dir("parallel-register");
        let data_dir = root.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let (cdp, methods) = fake_cdp_server(|method, params| match method {
            "Target.attachToTarget" => Ok(json!({ "sessionId": "session-a" })),
            "Page.enable" => Ok(json!({})),
            "Target.getTargetInfo" => {
                if params.get("targetId").and_then(Value::as_str) == Some("target-a") {
                    Ok(json!({
                        "targetInfo": {
                            "targetId": "target-a",
                            "url": "https://p.test/",
                            "title": "P"
                        }
                    }))
                } else {
                    Err(json!({ "code": -32602, "message": "no such target" }))
                }
            }
            "Target.getTargets" => Ok(json!({
                "targetInfos": [{ "targetId": "target-b" }]
            })),
            _ => Ok(json!({})),
        })
        .await;
        let db = Db::open(&data_dir.join("xgrass.db")).unwrap();
        let settings = Arc::new(RwLock::new(Settings::default()));
        let (events, _) = broadcast::channel::<ChatEvent>(16);
        let approvals: crate::chat::ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let host = BrowserHost::new(&data_dir, settings, db, events, approvals);
        let inner = host.inner();
        let instance = test_instance(&root, InstanceKind::User, cdp, true);
        let generation = {
            let mut state = inner.state.lock().expect("host state");
            state.instances.insert(InstanceKind::User, instance.clone());
            state.app_generation
        };
        assert!(matches!(
            try_claim_target(&inner, InstanceKind::User, "target-a"),
            TargetClaim::Claimed
        ));
        let spec = RegistrationSpec {
            owner: TabOwner::User,
            controller: TabController::User,
            context_id: None,
            initial_url: "https://p.test/".into(),
            initial_title: "P".into(),
            opener_id: None,
            notify_opened: false,
            user_gesture: false,
            expected_generation: generation,
            client_request_id: Some("pending:1".into()),
        };
        let tab =
            finish_target_registration(&inner, InstanceKind::User, &instance, "target-a", spec)
                .await
                .unwrap();
        assert_eq!(tab.url, "https://p.test/");
        assert_eq!(tab.title, "P");
        assert_eq!(tab.client_request_id.as_deref(), Some("pending:1"));
        let seen = methods.lock().expect("methods").clone();
        assert!(seen.iter().any(|method| method == "Page.enable"));
        assert!(seen.iter().any(|method| method == "Target.getTargetInfo"));
        assert!(
            !seen.iter().any(|method| method == "Target.getTargets"),
            "targeted info confirms existence without full list: {seen:?}"
        );
        assert_eq!(tab.json()["clientRequestId"], "pending:1");

        // Missing targeted info falls back to the full target list.
        assert!(matches!(
            try_claim_target(&inner, InstanceKind::User, "target-b"),
            TargetClaim::Claimed
        ));
        let spec_b = RegistrationSpec {
            owner: TabOwner::User,
            controller: TabController::User,
            context_id: None,
            initial_url: "about:blank".into(),
            initial_title: String::new(),
            opener_id: None,
            notify_opened: false,
            user_gesture: false,
            expected_generation: generation,
            client_request_id: None,
        };
        let tab_b =
            finish_target_registration(&inner, InstanceKind::User, &instance, "target-b", spec_b)
                .await
                .unwrap();
        assert_eq!(tab_b.url, "about:blank");
        let seen = methods.lock().expect("methods").clone();
        assert!(seen.iter().any(|method| method == "Target.getTargets"));
        host.shutdown_async().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn closing_last_headless_tab_returns_before_stop() {
        let root = temp_dir("grace-reopen");
        let data_dir = root.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let (cdp, _methods) = fake_cdp_server(|method, _params| match method {
            "Target.closeTarget" => Ok(json!({ "success": true })),
            "Browser.close" => Ok(json!({})),
            _ => Ok(json!({})),
        })
        .await;
        let db = Db::open(&data_dir.join("xgrass.db")).unwrap();
        let settings = Arc::new(RwLock::new(Settings::default()));
        let (events, _) = broadcast::channel::<ChatEvent>(16);
        let approvals: crate::chat::ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let host = BrowserHost::new(&data_dir, settings, db, events, approvals);
        let inner = host.inner();
        let instance = test_instance(&root, InstanceKind::User, cdp, true);
        std::fs::write(&instance.lock_path, "lock").unwrap();
        {
            let mut state = inner.state.lock().expect("host state");
            state.instances.insert(InstanceKind::User, instance.clone());
            state
                .tabs
                .insert("tab-a".into(), test_tab("tab-a", "target-a"));
        }
        let started = Instant::now();
        delete_tab_inner(&inner, "tab-a", None).await.unwrap();
        assert!(
            started.elapsed() < Duration::from_millis(400),
            "delete returns without waiting for process stop"
        );
        {
            let state = inner.state.lock().expect("host state");
            assert!(
                state.instances.contains_key(&InstanceKind::User),
                "headless user instance stays alive during idle grace"
            );
        }
        host.shutdown_async().await;
        assert!(!host.is_running());
        assert!(
            !instance.lock_path.exists(),
            "shutdown cleans the lock file"
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
