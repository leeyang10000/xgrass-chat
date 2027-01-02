//! App catalog: dual-channel directory scan, run-state tracking and shared
//! manager state. Release apps live at `release_root/{id}/app/app.json`; dev
//! apps live at `workdir/tasks/{taskId}/apps/{id}/app/app.json`.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Instant, SystemTime};

use serde_json::Value;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use crate::error::{codes, AppError};
use crate::inbox::AppInbox;
use crate::manifest::{self, AppManifest};
use crate::runtime::{self, RunningApp};
use crate::types::{
    AppCapabilities, AppChannel, AppDiagnostic, AppEvent, AppKey, AppListPayload, AppMcpCapability,
    AppMessageInput, AppMessageRecord, AppOpenRecord, AppSkillCapability, AppStatus, AppSummary,
};

/// Where the manager looks for apps. Core constructs this with
/// `$XGRASS_HOME/apps` and the active workdir.
#[derive(Debug, Clone)]
pub struct AppConfig {
    pub release_root: PathBuf,
    pub workdir: PathBuf,
    /// Preferred Python interpreter for `runtime=python` services and `.py`
    /// scripts. Core points this at the managed venv when it is installed;
    /// PATH / `XGRASS_PYTHON` remain fallbacks.
    pub python: Option<PathBuf>,
    /// Preferred Node interpreter for `runtime=node` services and `.js`
    /// scripts. Core points this at the managed Node runtime when present.
    pub node: Option<PathBuf>,
    /// Preferred `git` for initializing a new dev app repository. Core points
    /// this at the managed portable Git when it is installed.
    pub git: Option<PathBuf>,
    /// Bundled `built-in-apps/` directory. When present, `AppManager::new`
    /// seeds/upgrades its `release` apps before scanning the catalog.
    pub builtin_apps: Option<PathBuf>,
}

impl AppConfig {
    pub fn new(release_root: impl Into<PathBuf>, workdir: impl Into<PathBuf>) -> Self {
        Self {
            release_root: release_root.into(),
            workdir: workdir.into(),
            python: None,
            node: None,
            git: None,
            builtin_apps: None,
        }
    }

    pub fn with_interpreters(mut self, python: Option<PathBuf>, node: Option<PathBuf>) -> Self {
        self.python = python;
        self.node = node;
        self
    }

    pub fn with_git(mut self, git: Option<PathBuf>) -> Self {
        self.git = git;
        self
    }

    pub fn with_builtin_apps(mut self, dir: impl Into<PathBuf>) -> Self {
        self.builtin_apps = Some(dir.into());
        self
    }
}

/// Independent bearer tokens for one installed app's service processes, MCP
/// servers and message gateway. Tokens never enter summaries, events, history
/// or logs; Debug prints only redacted placeholders.
#[derive(Clone)]
pub(crate) struct AppTokens {
    pub service: String,
    pub mcp: String,
    pub message: String,
}

impl AppTokens {
    pub(crate) fn generate() -> Self {
        let token = || format!("xg_{}", uuid::Uuid::new_v4().simple());
        Self {
            service: token(),
            mcp: token(),
            message: token(),
        }
    }
}

impl fmt::Debug for AppTokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AppTokens(redacted)")
    }
}

/// One successfully scanned app install.
#[derive(Clone)]
pub(crate) struct InstalledApp {
    pub key: AppKey,
    pub manifest: AppManifest,
    pub channel: AppChannel,
    pub task_id: Option<i64>,
    /// Canonical install root (`apps/{id}` or `tasks/{id}/apps/{id}`).
    pub root_dir: PathBuf,
    /// Canonical `root_dir/app`.
    pub app_dir: PathBuf,
    /// `root_dir/data` (created lazily).
    pub data_dir: PathBuf,
    pub relative_path: String,
    pub diagnostics: Vec<String>,
    pub tokens: AppTokens,
    pub builtin: bool,
    /// Revision of the validated manifest logo at scan time (`None` when the
    /// manifest declares none or the file failed validation).
    pub logo_rev: Option<String>,
}

impl fmt::Debug for InstalledApp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InstalledApp")
            .field("key", &self.key)
            .field("id", &self.manifest.id)
            .field("channel", &self.channel)
            .field("task_id", &self.task_id)
            .field("app_dir", &self.app_dir)
            .field("tokens", &self.tokens)
            .finish()
    }
}

impl InstalledApp {
    pub(crate) fn summary(&self, status: AppStatus, error: Option<String>) -> AppSummary {
        AppSummary {
            key: self.key.as_string(),
            id: self.manifest.id.clone(),
            name: self.manifest.name.clone(),
            version: self.manifest.version.clone(),
            description: self.manifest.description.clone(),
            i18n: self.manifest.i18n.clone(),
            icon: self.manifest.icon.clone(),
            logo: self.logo_rev.clone(),
            category: self.manifest.category.clone(),
            channel: self.channel,
            task_id: self.task_id,
            status,
            error,
            diagnostics: self.diagnostics.clone(),
            ui_type: self.manifest.ui.kind.as_str().to_string(),
            services: self
                .manifest
                .services
                .iter()
                .map(|service| service.id.clone())
                .collect(),
            mcp_servers: self
                .manifest
                .mcp
                .iter()
                .map(|server| server.name.clone())
                .collect(),
            skills: self.manifest.skills.clone(),
            path: self.relative_path.clone(),
            builtin: self.builtin,
            multi_instance: self.manifest.multi_instance,
            xgrass_chat_version_requirement: self.manifest.xgrass_chat_version_requirement.clone(),
            platforms: self.manifest.platforms.clone(),
            hardware: self.manifest.hardware.clone(),
        }
    }

    /// Environment every app process (service, script, MCP) receives.
    pub(crate) fn process_env(&self, gateway_port: Option<u16>) -> BTreeMap<String, String> {
        let mut env = BTreeMap::new();
        env.insert("XGRASS_APP_ID".into(), self.manifest.id.clone());
        env.insert("XGRASS_APP_KEY".into(), self.key.as_string());
        env.insert(
            "XGRASS_APP_DIR".into(),
            native_path(&self.app_dir).to_string_lossy().into_owned(),
        );
        env.insert(
            "XGRASS_APP_DATA".into(),
            native_path(&self.data_dir).to_string_lossy().into_owned(),
        );
        env.insert("XGRASS_APP_CHANNEL".into(), self.channel.as_str().into());
        env.insert("XGRASS_APP_TOKEN".into(), self.tokens.service.clone());
        env.insert(
            "XGRASS_APP_MESSAGE_TOKEN".into(),
            self.tokens.message.clone(),
        );
        env.insert("XGRASS_APP_MCP_TOKEN".into(), self.tokens.mcp.clone());
        env.insert(
            "XGRASS_AGENT_URL".into(),
            format!("http://127.0.0.1:{}", gateway_port.unwrap_or(0)),
        );
        env
    }

    /// Extra environment for one service process: allocated loopback port,
    /// service identity and the versioned Host API base URL.
    pub(crate) fn process_env_for_service(
        &self,
        gateway_port: Option<u16>,
        service_id: &str,
        port: u16,
    ) -> BTreeMap<String, String> {
        let mut env = self.process_env(gateway_port);
        env.insert("XGRASS_SERVICE_ID".into(), service_id.to_string());
        env.insert("XGRASS_SERVICE_PORT".into(), port.to_string());
        env.insert("PORT".into(), port.to_string());
        let normalized: String = service_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_uppercase()
                } else {
                    '_'
                }
            })
            .collect();
        env.insert(
            format!("XGRASS_APP_SERVICE_{normalized}_PORT"),
            port.to_string(),
        );
        env.insert(
            "XGRASS_HOST_API_URL".into(),
            format!(
                "http://127.0.0.1:{}/internal/host-api/v1",
                gateway_port.unwrap_or(0)
            ),
        );
        env
    }
}

/// Shared state between the manager and the gateway handlers.
pub(crate) struct ManagerInner {
    pub config: RwLock<AppConfig>,
    pub apps: RwLock<BTreeMap<AppKey, Arc<InstalledApp>>>,
    pub diagnostics: RwLock<Vec<AppDiagnostic>>,
    pub running: Mutex<HashMap<AppKey, RunningApp>>,
    pub errors: Mutex<HashMap<AppKey, String>>,
    pub inbox: Arc<AppInbox>,
    pub outbox: Arc<crate::outbox::AppOutbox>,
    pub events: broadcast::Sender<AppEvent>,
    /// Per-app start/stop mutexes. The map lock is only held to get/create
    /// an entry; different apps start and stop concurrently.
    pub lifecycle_locks: Mutex<HashMap<AppKey, Arc<tokio::sync::Mutex<()>>>>,
    /// In-process static UI bytes keyed by (app key, relative path). Entries
    /// are keyed by mtime+size so a rewrite invalidates the cached body.
    pub ui_files: Mutex<HashMap<(String, String), CachedUiFile>>,
    pub rates: Mutex<HashMap<AppKey, Vec<Instant>>>,
    pub gateway_port: RwLock<Option<u16>>,
    pub shutting_down: AtomicBool,
    /// PTY bridge attached by core after the harness runtime is built.
    pub pty: RwLock<Option<Arc<dyn crate::pty::AppPtyHost>>>,
    /// Non-fatal diagnostics from the built-in seed step (for example a
    /// pre-existing non-builtin app whose id collides with a bundled app).
    pub builtin_diagnostics: Vec<AppDiagnostic>,
    /// Latest public host appearance snapshot injected by core.
    pub host_settings: RwLock<Option<crate::types::HostSettingsView>>,
    /// Broadcast channel for live host settings SSE subscribers.
    pub host_settings_tx: broadcast::Sender<crate::types::HostSettingsView>,
    /// One bounded activity stream per currently running app run generation.
    pub activity: Mutex<HashMap<AppKey, Arc<crate::activity::ActivityStream>>>,
    /// Monotonic generation source so a new run never reuses an old SSE id.
    pub activity_generation: AtomicU64,
    /// Host-issued per-run capability bound to host-PTY app instances. It is
    /// delivered only in that instance's UI URL (never a process token) and
    /// guards the new sensitive PTY endpoints.
    pub pty_access: Mutex<HashMap<AppKey, String>>,
    /// Per-run host access capabilities for Browser/Library, bound to the app
    /// key, kind and run generation. Revoked on stop/restart/failure/shutdown.
    pub host_access: Mutex<HashMap<(AppKey, crate::host::AccessKind), HostAccessEntry>>,
    /// Monotonic run generation for host-capable app starts.
    pub host_run_generation: AtomicU64,
    /// Narrow Browser bridge attached by core.
    pub browser_host: RwLock<Option<Arc<dyn crate::host::AppBrowserHost>>>,
    /// Narrow Library bridge attached by core.
    pub library_host: RwLock<Option<Arc<dyn crate::host::AppLibraryHost>>>,
    /// Narrow Knowledge bridge attached by core.
    pub knowledge_host: RwLock<Option<Arc<dyn crate::host::AppKnowledgeHost>>>,
    /// Narrow read-only Tasks bridge attached by core.
    pub tasks_host: RwLock<Option<Arc<dyn crate::host::AppTasksHost>>>,
    /// Narrow Schedule bridge attached by core.
    pub schedule_host: RwLock<Option<Arc<dyn crate::host::AppScheduleHost>>>,
    /// Narrow TTS bridge attached by core.
    pub tts_host: RwLock<Option<Arc<dyn crate::host::AppTtsHost>>>,
    /// Generic versioned Host API dispatcher attached by core.
    pub host_api: RwLock<Option<Arc<dyn crate::host::AppHostApi>>>,
    /// Latest host UI focus intent per running app run generation.
    pub focus: Mutex<HashMap<AppKey, FocusIntent>>,
    /// Wake channel for focus long-poll waiters.
    pub focus_tx: broadcast::Sender<AppKey>,
    /// Wake channel for Browser/Library WS clients when a run's access
    /// capability is revoked or rotated so old sockets close immediately.
    pub host_access_tx: broadcast::Sender<AppKey>,
    /// Manifest ids bundled by the host at startup: only these ids may use
    /// host capabilities at runtime, in addition to the release `.builtin`
    /// marker and manifest declaration checks.
    pub trusted_builtin_ids: std::collections::BTreeSet<String>,
    /// Monotonic per-app run generation. Every successful start allocates a
    /// fresh generation used to bind short-lived MCP/Host API authorizations.
    pub run_generation: AtomicU64,
    pub service_generations: Mutex<HashMap<AppKey, u64>>,
    /// Issued HTTP MCP bearer tokens keyed by token string. Revoked on any
    /// stop/restart/uninstall/shutdown of the owning app.
    pub mcp_tokens: Mutex<HashMap<String, McpTokenBinding>>,
}

/// Authorization binding for one short-lived HTTP MCP bearer token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpTokenBinding {
    pub key: AppKey,
    pub server: String,
    pub task_id: i64,
    pub generation: u64,
}

impl ManagerInner {
    pub(crate) fn current_generation(&self, key: &AppKey) -> Option<u64> {
        if !self.running.lock().expect("running lock").contains_key(key) {
            return None;
        }
        self.service_generations
            .lock()
            .expect("generation lock")
            .get(key)
            .copied()
    }

    pub(crate) fn next_generation(&self) -> u64 {
        self.run_generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1
    }

    pub(crate) fn revoke_mcp_tokens(&self, key: &AppKey) {
        let mut tokens = self.mcp_tokens.lock().expect("mcp tokens lock");
        tokens.retain(|_, binding| &binding.key != key);
    }

    pub(crate) fn issue_mcp_token(
        &self,
        key: &AppKey,
        server: &str,
        task_id: i64,
        generation: u64,
    ) -> String {
        let mut tokens = self.mcp_tokens.lock().expect("mcp tokens lock");
        issue_or_reuse_mcp_token(&mut tokens, key, server, task_id, generation)
    }

    pub(crate) fn resolve_mcp_token(
        &self,
        token: &str,
        key: &AppKey,
        server: &str,
        task_id: Option<i64>,
    ) -> Result<McpTokenBinding, AppError> {
        let binding = self
            .mcp_tokens
            .lock()
            .expect("mcp tokens lock")
            .get(token)
            .cloned()
            .ok_or_else(|| {
                AppError::new(codes::UNAUTHORIZED, "invalid or expired MCP bearer token")
            })?;
        if &binding.key != key || binding.server != server {
            return Err(AppError::new(
                codes::UNAUTHORIZED,
                "MCP bearer token is not valid for this app/server",
            ));
        }
        if let Some(task_id) = task_id {
            if binding.task_id != task_id {
                return Err(AppError::new(
                    codes::UNAUTHORIZED,
                    "MCP bearer token is not valid for this task",
                ));
            }
        }
        let generation = self.current_generation(key).ok_or_else(|| {
            AppError::new(codes::APP_STOPPED, format!("app {key} is not running"))
        })?;
        if binding.generation != generation {
            return Err(AppError::new(
                codes::UNAUTHORIZED,
                "MCP bearer token belongs to an older app run generation",
            ));
        }
        Ok(binding)
    }
}

/// Reuse the live token for this app/server/task/generation. Snapshots
/// (task preview, settings meta, later worker turns) used to mint a new
/// token and drop the previous one, so a worker still holding the old
/// bearer got HTTP 401 `invalid or expired MCP bearer token` on initialize.
fn issue_or_reuse_mcp_token(
    tokens: &mut HashMap<String, McpTokenBinding>,
    key: &AppKey,
    server: &str,
    task_id: i64,
    generation: u64,
) -> String {
    tokens.retain(|_, binding| !(&binding.key == key && binding.generation != generation));
    if let Some((existing, _)) = tokens.iter().find(|(_, binding)| {
        &binding.key == key
            && binding.server == server
            && binding.task_id == task_id
            && binding.generation == generation
    }) {
        return existing.clone();
    }
    let app_count = tokens
        .values()
        .filter(|binding| &binding.key == key)
        .count();
    if app_count >= 128 {
        let oldest = tokens
            .iter()
            .find(|(_, binding)| &binding.key == key)
            .map(|(token, _)| token.clone());
        if let Some(oldest) = oldest {
            tokens.remove(&oldest);
        }
    }
    let token = format!("xgm_{}", uuid::Uuid::new_v4().simple());
    tokens.insert(
        token.clone(),
        McpTokenBinding {
            key: key.clone(),
            server: server.to_string(),
            task_id,
            generation,
        },
    );
    token
}

/// Cached static UI file body plus validators for 304 responses.
pub(crate) struct CachedUiFile {
    pub etag: String,
    pub mime: &'static str,
    pub bytes: Vec<u8>,
    pub mtime: SystemTime,
    pub len: u64,
}

impl ManagerInner {
    pub(crate) fn lifecycle_mutex(&self, key: &AppKey) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.lifecycle_locks.lock().expect("lifecycle locks");
        map.entry(key.clone())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }
}

pub(crate) async fn lock_app_lifecycle(
    inner: &ManagerInner,
    key: &AppKey,
) -> tokio::sync::OwnedMutexGuard<()> {
    inner.lifecycle_mutex(key).lock_owned().await
}

pub(crate) async fn lock_app_lifecycles(
    inner: &ManagerInner,
    keys: impl IntoIterator<Item = AppKey>,
) -> Vec<tokio::sync::OwnedMutexGuard<()>> {
    let mut keys: Vec<AppKey> = keys.into_iter().collect();
    keys.sort();
    keys.dedup();
    let mut guards = Vec::with_capacity(keys.len());
    for key in keys {
        guards.push(lock_app_lifecycle(inner, &key).await);
    }
    guards
}

#[derive(Debug, Clone)]
pub struct HostAccessEntry {
    /// Run generation this token is bound to. Replaced on every start so
    /// equality of `token` already implies the current generation.
    #[allow(dead_code)]
    pub run: u64,
    pub token: String,
}

/// Latest focus request for one running app run generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusIntent {
    pub seq: u64,
    pub kind: String,
    pub id: String,
}

struct GatewayHandle {
    cancel: CancellationToken,
    join: tokio::task::JoinHandle<()>,
}

/// The one shared app manager for both shells. Construct with [`AppManager::new`]
/// (or [`AppManager::start`] to also bind the loopback gateway).
pub struct AppManager {
    pub(crate) inner: Arc<ManagerInner>,
    gateway: Mutex<Option<GatewayHandle>>,
}

impl Drop for AppManager {
    fn drop(&mut self) {
        if let Ok(mut gateway) = self.gateway.lock() {
            if let Some(handle) = gateway.take() {
                handle.cancel.cancel();
            }
        }
        if let Ok(config) = self.inner.config.read() {
            let _ = std::fs::remove_file(config.release_root.join(".gateway-port"));
        }
        // KillOnDrop/Job Object is not reliable once the test tokio runtime is
        // gone; drain running services here so unit tests cannot leak Node
        // children that keep piped stdout open.
        if let Ok(mut running) = self.inner.running.lock() {
            for (_, mut app) in running.drain() {
                for mut process in app.processes.drain(..) {
                    let _ = process.child.start_kill();
                }
            }
        }
    }
}

impl AppManager {
    /// Create the manager, ensure its roots exist and scan both channels.
    pub fn new(config: AppConfig) -> Result<Self, AppError> {
        let release_root = normalize_root(&config.release_root, "release root")?;
        let workdir = normalize_root(&config.workdir, "workdir")?;
        let builtin_apps = config.builtin_apps.clone();
        let config = AppConfig {
            release_root: release_root.clone(),
            workdir,
            python: config.python,
            node: config.node,
            git: config.git,
            builtin_apps,
        };
        let builtin_diagnostics = match config.builtin_apps.as_deref() {
            Some(dir) => sync_builtin_apps(dir, &release_root),
            None => Vec::new(),
        };
        let trusted_builtin_ids = config
            .builtin_apps
            .as_deref()
            .map(discover_trusted_builtin_ids)
            .unwrap_or_default();
        let inbox = AppInbox::open(release_root.join(".inbox.db"))?;
        let outbox = crate::outbox::AppOutbox::open(release_root.join(".outbox.db"))?;
        let (events, _) = broadcast::channel(256);
        let (host_settings_tx, _) = broadcast::channel(64);
        let (focus_tx, _) = broadcast::channel(64);
        let (host_access_tx, _) = broadcast::channel(64);
        let inner = Arc::new(ManagerInner {
            config: RwLock::new(config),
            apps: RwLock::new(BTreeMap::new()),
            diagnostics: RwLock::new(Vec::new()),
            running: Mutex::new(HashMap::new()),
            errors: Mutex::new(HashMap::new()),
            inbox: Arc::new(inbox),
            outbox: Arc::new(outbox),
            events,
            lifecycle_locks: Mutex::new(HashMap::new()),
            ui_files: Mutex::new(HashMap::new()),
            rates: Mutex::new(HashMap::new()),
            gateway_port: RwLock::new(None),
            shutting_down: AtomicBool::new(false),
            pty: RwLock::new(None),
            builtin_diagnostics,
            host_settings: RwLock::new(None),
            host_settings_tx,
            activity: Mutex::new(HashMap::new()),
            activity_generation: AtomicU64::new(0),
            pty_access: Mutex::new(HashMap::new()),
            host_access: Mutex::new(HashMap::new()),
            host_run_generation: AtomicU64::new(0),
            browser_host: RwLock::new(None),
            library_host: RwLock::new(None),
            knowledge_host: RwLock::new(None),
            tasks_host: RwLock::new(None),
            schedule_host: RwLock::new(None),
            tts_host: RwLock::new(None),
            host_api: RwLock::new(None),
            focus: Mutex::new(HashMap::new()),
            focus_tx,
            host_access_tx,
            trusted_builtin_ids,
            run_generation: AtomicU64::new(0),
            service_generations: Mutex::new(HashMap::new()),
            mcp_tokens: Mutex::new(HashMap::new()),
        });
        scan_into(&inner)?;
        Ok(Self {
            inner,
            gateway: Mutex::new(None),
        })
    }

    /// Attach the generic Host API dispatcher used by app services.
    pub fn attach_host_api(&self, host: Arc<dyn crate::host::AppHostApi>) {
        *self.inner.host_api.write().expect("host api lock") = Some(host);
    }

    /// True only for a trusted bundled built-in release app seeded by this
    /// host. Generic host capabilities that mutate host-visible state (such as
    /// `approval.request`) are restricted to these apps.
    pub fn is_trusted_builtin_release(&self, key: &AppKey) -> bool {
        if key.channel() != AppChannel::Release || key.task_id().is_some() {
            return false;
        }
        let apps = self.inner.apps.read().expect("apps lock");
        let Some(app) = apps.get(key) else {
            return false;
        };
        app.builtin
            && app.channel == AppChannel::Release
            && app.task_id.is_none()
            && self.inner.trusted_builtin_ids.contains(&app.manifest.id)
            && crate::catalog::builtin_marker_valid(&app.root_dir, &app.manifest.id)
    }

    /// Attach the host PTY bridge used by the gateway WebSocket and app stop
    /// cleanup. Called by core once the harness runtime exists.
    pub fn attach_pty(&self, host: Arc<dyn crate::pty::AppPtyHost>) {
        *self.inner.pty.write().expect("pty host lock") = Some(host);
    }

    /// Attach the host Browser bridge (tabs, CDP stream relay, MCP).
    pub fn attach_browser(&self, host: Arc<dyn crate::host::AppBrowserHost>) {
        *self.inner.browser_host.write().expect("browser host lock") = Some(host);
    }

    /// Attach the host Library bridge (shared KB + artifacts HTTP contract).
    pub fn attach_library(&self, host: Arc<dyn crate::host::AppLibraryHost>) {
        *self.inner.library_host.write().expect("library host lock") = Some(host);
    }

    /// Attach the Knowledge bridge (personal collections + managed copies).
    pub fn attach_knowledge(&self, host: Arc<dyn crate::host::AppKnowledgeHost>) {
        *self
            .inner
            .knowledge_host
            .write()
            .expect("knowledge host lock") = Some(host);
    }

    /// Attach the read-only Tasks bridge (cross-session task snapshot + focus).
    pub fn attach_tasks(&self, host: Arc<dyn crate::host::AppTasksHost>) {
        *self.inner.tasks_host.write().expect("tasks host lock") = Some(host);
    }

    /// Attach the Schedule bridge (reminder catalog + delivery records).
    pub fn attach_schedule(&self, host: Arc<dyn crate::host::AppScheduleHost>) {
        *self
            .inner
            .schedule_host
            .write()
            .expect("schedule host lock") = Some(host);
    }

    /// Attach the TTS bridge (on-device mili-tts synthesis).
    pub fn attach_tts(&self, host: Arc<dyn crate::host::AppTtsHost>) {
        *self.inner.tts_host.write().expect("tts host lock") = Some(host);
    }

    /// Whether a Library host bridge is attached. Worker injection skips the
    /// host MCP when this is false instead of falling back to PTY.
    pub fn has_library_host(&self) -> bool {
        self.inner
            .library_host
            .read()
            .expect("library host lock")
            .is_some()
    }

    /// Whether a Knowledge host bridge is attached.
    pub fn has_knowledge_host(&self) -> bool {
        self.inner
            .knowledge_host
            .read()
            .expect("knowledge host lock")
            .is_some()
    }

    /// Whether a Tasks host bridge is attached. The Tasks host MCP is only
    /// injected while this is true; it never falls back to another capability.
    pub fn has_tasks_host(&self) -> bool {
        self.inner
            .tasks_host
            .read()
            .expect("tasks host lock")
            .is_some()
    }

    /// Whether a Schedule host bridge is attached.
    pub fn has_schedule_host(&self) -> bool {
        self.inner
            .schedule_host
            .read()
            .expect("schedule host lock")
            .is_some()
    }

    /// Whether a TTS host bridge is attached.
    pub fn has_tts_host(&self) -> bool {
        self.inner
            .tts_host
            .read()
            .expect("tts host lock")
            .is_some()
    }

    /// Publish the latest host focus intent for one running app run. Returns
    /// the new monotonic sequence number. Fails when the app is not running.
    pub fn publish_focus(&self, key: &AppKey, kind: &str, id: &str) -> Result<u64, AppError> {
        if !self
            .inner
            .running
            .lock()
            .expect("running lock")
            .contains_key(key)
        {
            return Err(AppError::new(
                codes::APP_STOPPED,
                format!("app {key} is not running"),
            ));
        }
        let seq = {
            let mut focus = self.inner.focus.lock().expect("focus lock");
            let next = focus.get(key).map(|entry| entry.seq).unwrap_or(0) + 1;
            focus.insert(
                key.clone(),
                FocusIntent {
                    seq: next,
                    kind: kind.to_string(),
                    id: id.to_string(),
                },
            );
            next
        };
        let _ = self.inner.focus_tx.send(key.clone());
        Ok(seq)
    }

    /// Long-poll the app's focus intent after `after`. Returns as soon as a
    /// newer intent exists or the timeout elapses (returning the current
    /// intent or `None` when none was ever published).
    pub async fn wait_focus(
        &self,
        key: &AppKey,
        after: u64,
        timeout: std::time::Duration,
    ) -> Option<FocusIntent> {
        wait_focus_inner(&self.inner, key, after, timeout).await
    }

    /// Store and broadcast the latest public host appearance snapshot. Core
    /// owns the settings database; `xgrass-app` only relays the safe view.
    pub fn publish_host_settings(&self, view: crate::types::HostSettingsView) {
        *self
            .inner
            .host_settings
            .write()
            .expect("host settings lock") = Some(view.clone());
        let _ = self.inner.host_settings_tx.send(view);
    }

    /// Latest published host settings snapshot, if core has published one.
    pub fn host_settings(&self) -> Option<crate::types::HostSettingsView> {
        self.inner
            .host_settings
            .read()
            .expect("host settings lock")
            .clone()
    }

    /// Subscribe to future host settings snapshots (one receiver per SSE client).
    pub fn subscribe_host_settings(&self) -> broadcast::Receiver<crate::types::HostSettingsView> {
        self.inner.host_settings_tx.subscribe()
    }

    /// Create the manager and bind the loopback gateway in one step.
    pub async fn start_with_gateway(config: AppConfig) -> Result<Arc<Self>, AppError> {
        let manager = Arc::new(Self::new(config)?);
        manager.start_gateway().await?;
        Ok(manager)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AppEvent> {
        self.inner.events.subscribe()
    }

    pub fn release_root(&self) -> PathBuf {
        self.inner
            .config
            .read()
            .expect("app config lock")
            .release_root
            .clone()
    }

    pub fn workdir(&self) -> PathBuf {
        self.inner
            .config
            .read()
            .expect("app config lock")
            .workdir
            .clone()
    }

    pub fn gateway_port(&self) -> Option<u16> {
        *self.inner.gateway_port.read().expect("gateway port lock")
    }

    pub fn inbox(&self) -> &AppInbox {
        &self.inner.inbox
    }

    /// Drain every queued inbound app message. Core batches the result into one
    /// lead turn.
    pub fn drain_inbox(&self) -> Vec<AppMessageRecord> {
        self.inner.inbox.drain().unwrap_or_else(|error| {
            tracing::error!("drain app inbox: {error}");
            Vec::new()
        })
    }

    pub fn list(&self) -> AppListPayload {
        let mut diagnostics = self
            .inner
            .diagnostics
            .read()
            .expect("diagnostics lock")
            .clone();
        diagnostics.extend(self.inner.builtin_diagnostics.iter().cloned());
        AppListPayload {
            apps: self.summaries(),
            diagnostics,
        }
    }

    pub fn summaries(&self) -> Vec<AppSummary> {
        let apps = self.inner.apps.read().expect("apps lock");
        let mut summaries: Vec<AppSummary> =
            apps.values().map(|app| self.summary_of(app)).collect();
        summaries.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.key.cmp(&right.key))
        });
        summaries
    }

    pub fn get(&self, key: &AppKey) -> Result<AppSummary, AppError> {
        let app = self.app(key)?;
        Ok(self.summary_of(&app))
    }

    pub fn get_by_key_str(&self, key: &str) -> Result<AppSummary, AppError> {
        let key = AppKey::parse(key)?;
        self.get(&key)
    }

    /// Re-validate and read the manifest logo of one app from disk. Used by
    /// `GET /api/apps/logo`, so the response always matches the file served
    /// (the `rev` in a summary can be stale until the next rescan).
    ///
    /// Errors: `invalid_arguments` for a malformed app id, `not_found` for an
    /// unknown app, an app without a logo or a logo that fails validation. The
    /// messages never contain absolute paths.
    pub fn logo(&self, key: &AppKey) -> Result<crate::logo::AppLogo, AppError> {
        manifest::validate_id(key.id())
            .map_err(|error| AppError::new(codes::INVALID_ARGUMENTS, error.message))?;
        let app = self.app(key)?;
        let Some(relative) = app.manifest.logo.as_deref() else {
            return Err(AppError::new(codes::NOT_FOUND, "app has no logo"));
        };
        crate::logo::load_logo(&app.app_dir, relative).map_err(|reason| {
            AppError::new(
                codes::NOT_FOUND,
                format!("app logo is unavailable: {reason}"),
            )
        })
    }

    pub fn diagnostics(&self) -> Vec<AppDiagnostic> {
        let mut diagnostics = self
            .inner
            .diagnostics
            .read()
            .expect("diagnostics lock")
            .clone();
        diagnostics.extend(self.inner.builtin_diagnostics.iter().cloned());
        diagnostics
    }

    /// Data directory for one installed app (`XGRASS_APP_DATA`).
    pub fn data_dir(&self, key: &AppKey) -> Result<PathBuf, AppError> {
        Ok(self.app(key)?.data_dir.clone())
    }

    pub(crate) fn app(&self, key: &AppKey) -> Result<Arc<InstalledApp>, AppError> {
        self.inner
            .apps
            .read()
            .expect("apps lock")
            .get(key)
            .cloned()
            .ok_or_else(|| AppError::not_found(key))
    }

    pub(crate) fn summary_of(&self, app: &InstalledApp) -> AppSummary {
        let (status, error) = self.status_of(&app.key);
        app.summary(status, error)
    }

    pub(crate) fn status_of(&self, key: &AppKey) -> (AppStatus, Option<String>) {
        if self
            .inner
            .running
            .lock()
            .expect("running lock")
            .contains_key(key)
        {
            return (AppStatus::Running, None);
        }
        if let Some(error) = self
            .inner
            .errors
            .lock()
            .expect("errors lock")
            .get(key)
            .cloned()
        {
            return (AppStatus::Error, Some(error));
        }
        (AppStatus::Stopped, None)
    }

    pub(crate) fn emit(&self, event: AppEvent) {
        let _ = self.inner.events.send(event);
    }

    /// Publish the started phase for one observed worker tool call. Returns
    /// `None` when the app has no active run generation.
    pub fn activity_started(
        &self,
        key: &AppKey,
        call_id: &str,
        server: &str,
        tool: &str,
        detail: Option<Value>,
    ) -> Option<crate::activity::AppActivityCall> {
        crate::activity::start_call(
            &self.inner,
            key,
            call_id,
            server,
            tool,
            now_millis(),
            detail,
        )
    }

    /// Publish exactly one terminal phase for a previously started call.
    pub fn activity_finished(
        &self,
        call: &crate::activity::AppActivityCall,
        phase: &str,
        detail: Option<Value>,
    ) {
        crate::activity::finish_call(&self.inner, call, phase, now_millis(), detail);
    }

    /// Re-scan both channels. Existing tokens survive so a rescan never breaks
    /// a running app's environment.
    pub fn rescan(&self) -> Result<(), AppError> {
        scan_into(&self.inner)?;
        self.emit(AppEvent::CatalogChanged);
        Ok(())
    }

    /// Update the active workdir and rescan dev apps. Running dev apps from the
    /// old workdir are stopped; release apps keep their run state.
    pub async fn set_workdir(&self, workdir: &Path) -> Result<(), AppError> {
        let workdir = normalize_root(workdir, "workdir")?;
        if self.inner.config.read().expect("app config lock").workdir == workdir {
            return Ok(());
        }
        let mut dev_keys: Vec<AppKey> = self
            .inner
            .running
            .lock()
            .expect("running lock")
            .keys()
            .filter(|key| matches!(key, AppKey::Dev { .. }))
            .cloned()
            .collect();
        {
            let apps = self.inner.apps.read().expect("apps lock");
            for key in apps.keys() {
                if matches!(key, AppKey::Dev { .. }) && !dev_keys.contains(key) {
                    dev_keys.push(key.clone());
                }
            }
        }
        {
            let locks = self.inner.lifecycle_locks.lock().expect("lifecycle locks");
            for key in locks.keys() {
                if matches!(key, AppKey::Dev { .. }) && !dev_keys.contains(key) {
                    dev_keys.push(key.clone());
                }
            }
        }
        let _guards = lock_app_lifecycles(&self.inner, dev_keys.clone()).await;
        if self.inner.config.read().expect("app config lock").workdir == workdir {
            return Ok(());
        }
        for key in &dev_keys {
            let _ = runtime::stop_locked(&self.inner, key).await;
        }
        {
            // Drop old dev entries so the new workdir's apps get fresh tokens
            // instead of inheriting credentials from the previous tree.
            let mut apps = self.inner.apps.write().expect("apps lock");
            apps.retain(|key, _| matches!(key, AppKey::Release { .. }));
        }
        {
            let mut config = self.inner.config.write().expect("app config lock");
            config.workdir = workdir;
        }
        scan_into(&self.inner)?;
        self.emit(AppEvent::CatalogChanged);
        Ok(())
    }

    /// Alias for [`AppManager::open_record`].
    pub fn open(&self, key: &AppKey) -> Result<AppOpenRecord, AppError> {
        self.open_record(key)
    }

    /// Start the installed built-in apps after all host bridges have been
    /// attached. Each app has its own timeout and failure is independent;
    /// already-running apps are left untouched. Starts run concurrently so one
    /// slow app cannot stall the others. `start_browser` follows the
    /// worker-browser setting (a manually disabled browser is never secretly
    /// restarted by tools).
    pub async fn autostart_builtins(&self, start_browser: bool) -> Vec<(String, String)> {
        let installed: Vec<Arc<InstalledApp>> = self
            .inner
            .apps
            .read()
            .expect("apps lock")
            .values()
            .cloned()
            .collect();
        let mut keys = Vec::new();
        for app in installed {
            if app.channel != AppChannel::Release {
                continue;
            }
            // Lightweight host bridges (Tasks, Schedule, …) still start from
            // `host.any()` even when the fixture omits `autostart`. Apps that
            // also declare a service process (Local Models + host.tts) must
            // set `autostart: true` or stay stopped.
            if !app.manifest.autostart
                && (!app.manifest.host.any() || !app.manifest.services.is_empty())
            {
                continue;
            }
            let wants_browser = app.manifest.host.browser
                || app
                    .manifest
                    .capabilities
                    .iter()
                    .any(|capability| capability == "browser.tabs");
            if wants_browser && !start_browser {
                continue;
            }
            if self
                .inner
                .running
                .lock()
                .expect("running lock")
                .contains_key(&app.key)
            {
                continue;
            }
            keys.push(app.key.clone());
        }
        let inner = self.inner.clone();
        let results = futures_util::future::join_all(keys.into_iter().map(|key| {
            let inner = inner.clone();
            async move {
                let mutex = inner.lifecycle_mutex(&key);
                let _guard = mutex.lock().await;
                match tokio::time::timeout(
                    std::time::Duration::from_secs(10),
                    runtime::start_locked(&inner, &key),
                )
                .await
                {
                    Ok(Ok(_)) => None,
                    Ok(Err(error)) => Some((key.as_string(), error.message)),
                    Err(_) => Some((key.as_string(), "autostart timed out after 10s".to_string())),
                }
            }
        }))
        .await;
        results.into_iter().flatten().collect()
    }

    /// Build the `AppOpenRecord` for an installed, running app. The URL is the
    /// only iframe address the UI receives.
    pub fn open_record(&self, key: &AppKey) -> Result<AppOpenRecord, AppError> {
        let app = self.app(key)?;
        let (status, _) = self.status_of(key);
        if status != AppStatus::Running {
            return Err(AppError::new(
                codes::APP_STOPPED,
                format!("app {key} is not running"),
            ));
        }
        let port = self
            .gateway_port()
            .ok_or_else(|| AppError::new(codes::GATEWAY, "app gateway is not running"))?;
        let mut url = crate::gateway::ui_url(port, &app)?;
        if app.manifest.host.pty {
            if let Some(capability) = self
                .inner
                .pty_access
                .lock()
                .expect("pty access lock")
                .get(key)
                .cloned()
            {
                let separator = if url.contains('?') { '&' } else { '?' };
                url.push_str(&format!("{separator}ptyAccess={capability}"));
            }
        }
        // Browser and Library host capabilities travel in the URL fragment
        // (never sent as a Referer) so each running app instance's frame gets
        // its own per-run token.
        {
            let access = self.inner.host_access.lock().expect("host access lock");
            let mut fragment = String::new();
            for kind in [
                crate::host::AccessKind::Browser,
                crate::host::AccessKind::Library,
                crate::host::AccessKind::Tasks,
                crate::host::AccessKind::Knowledge,
                crate::host::AccessKind::Schedule,
                crate::host::AccessKind::Tts,
            ] {
                if let Some(entry) = access.get(&(key.clone(), kind)) {
                    if !fragment.is_empty() {
                        fragment.push('&');
                    }
                    fragment.push_str(&format!("{}={}", kind.fragment_key(), entry.token));
                }
            }
            if !fragment.is_empty() {
                url.push('#');
                url.push_str(&fragment);
            }
        }
        Ok(AppOpenRecord {
            app: self.summary_of(&app),
            url,
        })
    }

    /// Snapshot running apps visible to one worker task: release apps are
    /// visible everywhere; dev apps only inside their own task.
    pub fn worker_capabilities(&self, task_id: i64) -> Vec<AppCapabilities> {
        let running_keys: Vec<AppKey> = self
            .inner
            .running
            .lock()
            .expect("running lock")
            .keys()
            .cloned()
            .collect();
        let apps = self.inner.apps.read().expect("apps lock");
        let mut out = Vec::new();
        let mut keys = running_keys;
        keys.sort();
        for key in keys {
            let Some(app) = apps.get(&key) else {
                continue;
            };
            if let AppKey::Dev { task_id: owner, .. } = key {
                if owner != task_id {
                    continue;
                }
            }
            let mut skills = Vec::new();
            for skill_path in &app.manifest.skills {
                match load_app_skill(app, skill_path) {
                    Ok(skill) => skills.push(skill),
                    Err(error) => {
                        tracing::warn!(
                            app = %app.key,
                            skill = %skill_path,
                            "skip app skill: {}",
                            error.message
                        );
                    }
                }
            }
            let mcp = self.command_mcp_capabilities(app, task_id);
            out.push(AppCapabilities {
                key: key.clone(),
                app_id: app.manifest.id.clone(),
                app_name: app.manifest.name.clone(),
                channel: app.channel,
                task_id: app.task_id,
                skills,
                mcp,
            });
        }
        out
    }

    /// Build the MCP capability snapshot for one running app and task. HTTP
    /// MCP entries reuse the bearer token already bound to this app, server,
    /// task and run generation so preview/meta snapshots cannot 401 a live
    /// worker's `load_tools` connection.
    fn command_mcp_capabilities(&self, app: &InstalledApp, task_id: i64) -> Vec<AppMcpCapability> {
        let gateway_port = self.gateway_port();
        let env = app.process_env(gateway_port);
        let generation = self.inner.current_generation(&app.key);
        let mut out = Vec::new();
        for server in &app.manifest.mcp {
            if server.is_http_mcp() {
                let (Some(service_id), Some(path), Some(generation)) =
                    (&server.service, &server.path, generation)
                else {
                    continue;
                };
                let port = self
                    .inner
                    .running
                    .lock()
                    .expect("running lock")
                    .get(&app.key)
                    .and_then(|running| running.service_ports.get(service_id).copied());
                let Some(_port) = port else {
                    continue;
                };
                let token = self
                    .inner
                    .issue_mcp_token(&app.key, &server.name, task_id, generation);
                let base = format!(
                    "http://127.0.0.1:{}/internal/mcp/v1",
                    gateway_port.unwrap_or(0)
                );
                let url = match &app.key {
                    AppKey::Release { id } => format!("{base}/release/{id}/{}", server.name),
                    AppKey::Dev { task_id, id } => {
                        format!("{base}/dev/{task_id}/{id}/{}", server.name)
                    }
                };
                out.push(AppMcpCapability {
                    name: server.name.clone(),
                    command: String::new(),
                    args: Vec::new(),
                    env: BTreeMap::new(),
                    cwd: app.app_dir.clone(),
                    host_kind: None,
                    http: Some(crate::types::AppHttpMcpCapability {
                        service: service_id.clone(),
                        path: path.clone(),
                        url,
                        token,
                    }),
                    aliases: server.aliases.clone(),
                });
                continue;
            }
            let mut server_env = env.clone();
            for (name, value) in &server.env {
                server_env.insert(name.clone(), value.clone());
            }
            out.push(AppMcpCapability {
                name: server.name.clone(),
                command: server.command.clone(),
                args: server.args.clone(),
                env: server_env,
                cwd: app.app_dir.clone(),
                host_kind: (server.command.trim() == "host")
                    .then(|| crate::host::HostKind::from_mcp_name(&server.name))
                    .flatten(),
                http: None,
                aliases: server.aliases.clone(),
            });
        }
        out
    }

    /// Build the capability snapshot for all running apps (used by tests and
    /// future UI inspection); dev filtering still applies for a task context.
    pub fn capabilities_for_task(&self, task_id: Option<i64>) -> Vec<AppCapabilities> {
        match task_id {
            Some(task_id) => self.worker_capabilities(task_id),
            None => {
                let mut all = Vec::new();
                let task_ids: Vec<i64> = self
                    .inner
                    .running
                    .lock()
                    .expect("running lock")
                    .keys()
                    .filter_map(|key| key.task_id())
                    .collect();
                let mut seen = std::collections::BTreeSet::new();
                for task_id in task_ids {
                    for cap in self.worker_capabilities(task_id) {
                        if seen.insert(cap.key.clone()) {
                            all.push(cap);
                        }
                    }
                }
                // Release capabilities are included by any task snapshot; add
                // them directly when no task exists.
                let running_keys: Vec<AppKey> = self
                    .inner
                    .running
                    .lock()
                    .expect("running lock")
                    .keys()
                    .cloned()
                    .collect();
                let apps = self.inner.apps.read().expect("apps lock");
                for key in running_keys {
                    if seen.contains(&key) {
                        continue;
                    }
                    let Some(app) = apps.get(&key) else {
                        continue;
                    };
                    if !matches!(key, AppKey::Release { .. }) {
                        continue;
                    }
                    let mut skills = Vec::new();
                    for skill_path in &app.manifest.skills {
                        if let Ok(skill) = load_app_skill(app, skill_path) {
                            skills.push(skill);
                        }
                    }
                    let mcp = self.command_mcp_capabilities(app, 0);
                    all.push(AppCapabilities {
                        key: key.clone(),
                        app_id: app.manifest.id.clone(),
                        app_name: app.manifest.name.clone(),
                        channel: app.channel,
                        task_id: app.task_id,
                        skills,
                        mcp,
                    });
                }
                all.sort_by(|a, b| a.key.cmp(&b.key));
                all
            }
        }
    }

    /// Queue one durable host event for an app (for example a compaction
    /// archive request). Events survive app stops and are delivered in order
    /// after the app acknowledges its cursor.
    pub fn enqueue_host_event(
        &self,
        key: &AppKey,
        event_type: &str,
        payload: Value,
    ) -> Result<u64, AppError> {
        self.inner
            .outbox
            .enqueue(&key.as_string(), event_type, payload)
    }

    /// Queue one app message through the same validation path as the gateway.
    /// Used by the shell command/API for UI-side `appSendMessage` where the
    /// shell has already identified the app.
    pub fn submit_message(
        &self,
        key: &AppKey,
        input: AppMessageInput,
    ) -> Result<AppMessageRecord, AppError> {
        submit_message_inner(&self.inner, key, input)
    }

    /// Shut down the gateway and every running app process tree. Idempotent.
    pub async fn shutdown(&self) {
        self.inner.shutting_down.store(true, Ordering::SeqCst);
        if let Some((cancel, join)) = self.take_gateway_handle() {
            cancel.cancel();
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), join).await;
        }
        let mut keys: Vec<AppKey> = self
            .inner
            .running
            .lock()
            .expect("running lock")
            .keys()
            .cloned()
            .collect();
        {
            let locks = self.inner.lifecycle_locks.lock().expect("lifecycle locks");
            for key in locks.keys() {
                if !keys.contains(key) {
                    keys.push(key.clone());
                }
            }
        }
        let _guards = lock_app_lifecycles(&self.inner, keys).await;
        runtime::stop_all_locked(&self.inner).await;
        clear_pty_access(&self.inner);
        clear_all_host_state(&self.inner);
        if let Ok(config) = self.inner.config.read() {
            let _ = std::fs::remove_file(config.release_root.join(".gateway-port"));
        }
        *self.inner.gateway_port.write().expect("gateway port lock") = None;
    }

    pub(crate) fn take_gateway_handle(
        &self,
    ) -> Option<(CancellationToken, tokio::task::JoinHandle<()>)> {
        let handle = self.gateway.lock().expect("gateway lock").take()?;
        *self.inner.gateway_port.write().expect("gateway port lock") = None;
        Some((handle.cancel, handle.join))
    }

    pub(crate) fn register_gateway_handle(
        &self,
        port: u16,
        cancel: CancellationToken,
        join: tokio::task::JoinHandle<()>,
    ) {
        *self.gateway.lock().expect("gateway lock") = Some(GatewayHandle { cancel, join });
        *self.inner.gateway_port.write().expect("gateway port lock") = Some(port);
    }
}

pub(crate) fn submit_message_inner(
    inner: &Arc<ManagerInner>,
    key: &AppKey,
    input: AppMessageInput,
) -> Result<AppMessageRecord, AppError> {
    let app = {
        let apps = inner.apps.read().expect("apps lock");
        apps.get(key)
            .cloned()
            .ok_or_else(|| AppError::not_found(key))?
    };
    if !inner
        .running
        .lock()
        .expect("running lock")
        .contains_key(key)
    {
        return Err(AppError::new(
            codes::APP_STOPPED,
            format!("app {key} is not running"),
        ));
    }
    validate_message_input(&input)?;
    check_rate_limit_inner(inner, key)?;
    let record = message_record(&app, input);
    inner.inbox.push(record.clone())?;
    let _ = inner
        .events
        .send(AppEvent::MessageQueued { key: key.clone() });
    Ok(record)
}

pub(crate) fn check_rate_limit_inner(
    inner: &Arc<ManagerInner>,
    key: &AppKey,
) -> Result<(), AppError> {
    const WINDOW: std::time::Duration = std::time::Duration::from_secs(10);
    const LIMIT: usize = 20;
    let now = Instant::now();
    let mut rates = inner.rates.lock().expect("rate lock");
    let entries = rates.entry(key.clone()).or_default();
    entries.retain(|seen| now.duration_since(*seen) < WINDOW);
    if entries.len() >= LIMIT {
        return Err(AppError::new(
            codes::RATE_LIMITED,
            format!("too many app messages; at most {LIMIT} per 10 seconds"),
        ));
    }
    entries.push(now);
    Ok(())
}

pub(crate) fn validate_message_input(input: &AppMessageInput) -> Result<(), AppError> {
    if input.text.trim().is_empty() {
        return Err(AppError::new(
            codes::INVALID_ARGUMENTS,
            "message text must not be empty",
        ));
    }
    if input.text.len() > 64 * 1024 {
        return Err(AppError::new(
            codes::PAYLOAD_TOO_LARGE,
            "message text exceeds 64 KiB",
        ));
    }
    if input
        .markdown
        .as_deref()
        .is_some_and(|markdown| markdown.len() > 256 * 1024)
    {
        return Err(AppError::new(
            codes::PAYLOAD_TOO_LARGE,
            "message markdown exceeds 256 KiB",
        ));
    }
    if let Some(metadata) = &input.metadata {
        let size = metadata.to_string().len();
        if size > 16 * 1024 {
            return Err(AppError::new(
                codes::PAYLOAD_TOO_LARGE,
                "message metadata exceeds 16 KiB",
            ));
        }
    }
    Ok(())
}

pub(crate) fn message_record(app: &InstalledApp, input: AppMessageInput) -> AppMessageRecord {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0);
    AppMessageRecord {
        id: uuid::Uuid::new_v4().to_string(),
        app_key: app.key.as_string(),
        app_id: app.manifest.id.clone(),
        app_name: app.manifest.name.clone(),
        app_icon: app.manifest.icon.clone(),
        app_channel: app.channel,
        app_task_id: app.task_id,
        text: input.text,
        markdown: input.markdown,
        metadata: input.metadata,
        timestamp,
    }
}

/// Issue a fresh host-bound PTY access capability for one running app.
pub(crate) fn issue_pty_access(inner: &Arc<ManagerInner>, key: &AppKey) -> String {
    let capability = format!("pty_{}", uuid::Uuid::new_v4().simple());
    inner
        .pty_access
        .lock()
        .expect("pty access lock")
        .insert(key.clone(), capability.clone());
    capability
}

/// Revoke a run's PTY access capability on stop/uninstall/shutdown.
/// Resolve a released, running app for host routes without leaking the
/// gateway-private `app_for_route` helper into other modules.
pub(crate) fn app_for_running_key(
    inner: &Arc<ManagerInner>,
    key: &Result<AppKey, AppError>,
) -> Result<Arc<InstalledApp>, AppError> {
    let key = key.clone()?;
    let app = inner
        .apps
        .read()
        .expect("apps lock")
        .get(&key)
        .cloned()
        .ok_or_else(|| AppError::new(codes::UNKNOWN_APP, format!("unknown app {key}")))?;
    if !inner
        .running
        .lock()
        .expect("running lock")
        .contains_key(&key)
    {
        return Err(AppError::new(
            codes::APP_STOPPED,
            format!("app {key} is not running"),
        ));
    }
    Ok(app)
}

/// Wait for a focus intent newer than `after` on one manager. Shared by the
/// manager method and the gateway long-poll route.
pub(crate) async fn wait_focus_inner(
    inner: &Arc<ManagerInner>,
    key: &AppKey,
    after: u64,
    timeout: std::time::Duration,
) -> Option<FocusIntent> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let mut receiver = inner.focus_tx.subscribe();
        if let Some(intent) = inner.focus.lock().expect("focus lock").get(key).cloned() {
            if intent.seq > after {
                return Some(intent);
            }
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return None;
        }
        match tokio::time::timeout(remaining, receiver.recv()).await {
            Ok(Ok(changed)) if &changed == key => continue,
            Ok(Ok(_)) => continue,
            _ => return None,
        }
    }
}

pub(crate) fn revoke_pty_access(inner: &Arc<ManagerInner>, key: &AppKey) {
    inner
        .pty_access
        .lock()
        .expect("pty access lock")
        .remove(key);
}

pub(crate) fn clear_pty_access(inner: &Arc<ManagerInner>) {
    inner.pty_access.lock().expect("pty access lock").clear();
}

/// Issue fresh per-run Browser/Library access tokens for this app start.
/// Called after a run generation has been marked running. Bumps the run
/// generation and invalidates any previous tokens for this key.
pub(crate) fn issue_host_access(inner: &Arc<ManagerInner>, key: &AppKey) {
    let app = {
        let apps = inner.apps.read().expect("apps lock");
        apps.get(key).cloned()
    };
    let Some(app) = app else {
        return;
    };
    let run = inner
        .host_run_generation
        .fetch_add(1, Ordering::SeqCst)
        .wrapping_add(1)
        .max(1);
    let mut access = inner.host_access.lock().expect("host access lock");
    let mut kinds = Vec::new();
    if app.manifest.host.browser {
        kinds.push(crate::host::AccessKind::Browser);
    }
    if app.manifest.host.library {
        kinds.push(crate::host::AccessKind::Library);
    }
    if app.manifest.host.tasks {
        kinds.push(crate::host::AccessKind::Tasks);
    }
    if app.manifest.host.knowledge {
        kinds.push(crate::host::AccessKind::Knowledge);
    }
    if app.manifest.host.schedule {
        kinds.push(crate::host::AccessKind::Schedule);
    }
    if app.manifest.host.tts {
        kinds.push(crate::host::AccessKind::Tts);
    }
    if let Some(kind) = crate::host::AccessKind::from_app_id(&app.manifest.id) {
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    for kind in [
        crate::host::AccessKind::Browser,
        crate::host::AccessKind::Library,
        crate::host::AccessKind::Tasks,
        crate::host::AccessKind::Knowledge,
        crate::host::AccessKind::Schedule,
        crate::host::AccessKind::Tts,
    ] {
        access.remove(&(key.clone(), kind));
    }
    for kind in kinds {
        access.insert(
            (key.clone(), kind),
            HostAccessEntry {
                run,
                token: format!("xga_{}", uuid::Uuid::new_v4().simple()),
            },
        );
    }
    let _ = inner.host_access_tx.send(key.clone());
}

pub(crate) fn revoke_host_access(inner: &Arc<ManagerInner>, key: &AppKey) {
    let mut access = inner.host_access.lock().expect("host access lock");
    access.retain(|(entry_key, _), _| entry_key != key);
    let _ = inner.host_access_tx.send(key.clone());
}

/// Clear stale focus intents when an app's run ends.
pub(crate) fn clear_focus(inner: &Arc<ManagerInner>, key: &AppKey) {
    inner.focus.lock().expect("focus lock").remove(key);
}

pub(crate) fn clear_all_host_state(inner: &Arc<ManagerInner>) {
    inner.host_access.lock().expect("host access lock").clear();
    inner.focus.lock().expect("focus lock").clear();
}

/// Validate a browser/library access token against the app's current run.
pub(crate) fn host_access_valid(
    inner: &Arc<ManagerInner>,
    key: &AppKey,
    kind: crate::host::AccessKind,
    provided: Option<&str>,
) -> bool {
    let Some(provided) = provided else {
        return false;
    };
    if !inner
        .running
        .lock()
        .expect("running lock")
        .contains_key(key)
    {
        return false;
    }
    let access = inner.host_access.lock().expect("host access lock");
    let Some(entry) = access.get(&(key.clone(), kind)) else {
        return false;
    };
    crate::host::match_access_token(Some(&entry.token), Some(provided))
}

pub(crate) fn pty_access_valid(
    inner: &Arc<ManagerInner>,
    key: &AppKey,
    provided: Option<&str>,
) -> bool {
    let Some(provided) = provided.map(str::trim).filter(|value| !value.is_empty()) else {
        return false;
    };
    let guard = inner.pty_access.lock().expect("pty access lock");
    guard.get(key).is_some_and(|expected| expected == provided)
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// Convert a canonical Windows verbatim path (`\\?\C:\...`) into the native
/// spelling child processes and environment variables expect. On other
/// platforms this is a copy.
pub(crate) fn native_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

fn normalize_root(path: &Path, label: &str) -> Result<PathBuf, AppError> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| AppError::io("resolve current directory", error))?
            .join(path)
    };
    std::fs::create_dir_all(&absolute)
        .map_err(|error| AppError::io(format!("create {label} {}", absolute.display()), error))?;
    std::fs::canonicalize(&absolute).map_err(|error| {
        AppError::io(
            format!("canonicalize {label} {}", absolute.display()),
            error,
        )
    })
}

pub(crate) fn scan_into(inner: &Arc<ManagerInner>) -> Result<(), AppError> {
    let config = inner.config.read().expect("app config lock").clone();
    let mut diagnostics = Vec::new();
    let mut scanned: BTreeMap<AppKey, Arc<InstalledApp>> = BTreeMap::new();
    let old_apps = inner.apps.read().expect("apps lock").clone();

    // Release: release_root/{id}/app/app.json
    scan_release_root(
        &config.release_root,
        &old_apps,
        &mut scanned,
        &mut diagnostics,
    );
    // Dev: workdir/tasks/{task_id}/apps/{id}/app/app.json
    scan_dev_root(&config.workdir, &old_apps, &mut scanned, &mut diagnostics);

    *inner.apps.write().expect("apps lock") = scanned;
    *inner.diagnostics.write().expect("diagnostics lock") = diagnostics;
    Ok(())
}

fn scan_release_root(
    release_root: &Path,
    old_apps: &BTreeMap<AppKey, Arc<InstalledApp>>,
    scanned: &mut BTreeMap<AppKey, Arc<InstalledApp>>,
    diagnostics: &mut Vec<AppDiagnostic>,
) {
    let Ok(entries) = std::fs::read_dir(release_root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        let root_dir = entry.path();
        let relative = format!("apps/{name}");
        scan_one(
            root_dir,
            AppChannel::Release,
            None,
            &relative,
            release_root,
            old_apps,
            scanned,
            diagnostics,
        );
    }
}

fn scan_dev_root(
    workdir: &Path,
    old_apps: &BTreeMap<AppKey, Arc<InstalledApp>>,
    scanned: &mut BTreeMap<AppKey, Arc<InstalledApp>>,
    diagnostics: &mut Vec<AppDiagnostic>,
) {
    let tasks_dir = workdir.join("tasks");
    let Ok(tasks) = std::fs::read_dir(&tasks_dir) else {
        return;
    };
    for task_entry in tasks.flatten() {
        let task_name = task_entry.file_name().to_string_lossy().into_owned();
        let Ok(task_id) = task_name.parse::<i64>() else {
            continue;
        };
        if task_id <= 0 {
            continue;
        }
        let Ok(file_type) = task_entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        let apps_dir = task_entry.path().join("apps");
        let Ok(apps) = std::fs::read_dir(&apps_dir) else {
            continue;
        };
        let allowed_root = workdir.join("tasks").join(&task_name).join("apps");
        for app_entry in apps.flatten() {
            let name = app_entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(file_type) = app_entry.file_type() else {
                continue;
            };
            if !file_type.is_dir() {
                continue;
            }
            let relative = format!("tasks/{task_id}/apps/{name}");
            scan_one(
                app_entry.path(),
                AppChannel::Dev,
                Some(task_id),
                &relative,
                &allowed_root,
                old_apps,
                scanned,
                diagnostics,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_one(
    root_dir: PathBuf,
    channel: AppChannel,
    task_id: Option<i64>,
    relative: &str,
    allowed_root: &Path,
    old_apps: &BTreeMap<AppKey, Arc<InstalledApp>>,
    scanned: &mut BTreeMap<AppKey, Arc<InstalledApp>>,
    diagnostics: &mut Vec<AppDiagnostic>,
) {
    let dir_name = root_dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_string();
    let diagnosed = |message: String| AppDiagnostic {
        path: format!("{relative}/app/app.json"),
        key: None,
        message,
    };
    // Refuse symlinked install roots or app dirs (symlink escape).
    let Ok(root_meta) = std::fs::symlink_metadata(&root_dir) else {
        return;
    };
    if !root_meta.file_type().is_dir() {
        diagnostics.push(diagnosed(
            "install root is not a real directory (symlink or special file)".into(),
        ));
        return;
    }
    let app_path = root_dir.join("app");
    let app_meta = match std::fs::symlink_metadata(&app_path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            // A data-only root is the default-uninstall leftover kept for a
            // later restore; it is not a broken install.
            return;
        }
        Err(_) => return,
    };
    if !app_meta.file_type().is_dir() {
        diagnostics.push(diagnosed("app path is not a real directory".into()));
        return;
    }
    let manifest_link = app_path.join("app.json");
    let manifest_meta = match std::fs::symlink_metadata(&manifest_link) {
        Ok(meta) => meta,
        Err(_) => {
            diagnostics.push(diagnosed("missing app/app.json".into()));
            return;
        }
    };
    if manifest_meta.file_type().is_symlink() {
        diagnostics.push(diagnosed("app/app.json must not be a symlink".into()));
        return;
    }
    if !manifest_meta.file_type().is_file() {
        diagnostics.push(diagnosed("app/app.json is not a regular file".into()));
        return;
    }
    let allowed_root_canon = match std::fs::canonicalize(allowed_root) {
        Ok(path) => path,
        Err(error) => {
            diagnostics.push(diagnosed(format!("resolve install root: {error}")));
            return;
        }
    };
    let Ok(root_canon) = std::fs::canonicalize(&root_dir) else {
        return;
    };
    let Ok(app_canon) = std::fs::canonicalize(&app_path) else {
        return;
    };
    if !root_canon.starts_with(&allowed_root_canon) || !app_canon.starts_with(&root_canon) {
        diagnostics.push(diagnosed("install path escapes its channel root".into()));
        return;
    }
    let parsed = match manifest::read_manifest_file(&app_canon.join("app.json"), Some(channel)) {
        Ok(parsed) => parsed,
        Err(error) => {
            diagnostics.push(diagnosed(error.message));
            return;
        }
    };
    if parsed.manifest.id != dir_name {
        diagnostics.push(diagnosed(format!(
            "manifest id {:?} does not match directory name {:?}",
            parsed.manifest.id, dir_name
        )));
        return;
    }
    let key = match channel {
        AppChannel::Release => AppKey::release(dir_name.clone()),
        AppChannel::Dev => match task_id {
            Some(task_id) => AppKey::dev(task_id, dir_name.clone()),
            None => return,
        },
    };
    let tokens = old_apps
        .get(&key)
        .map(|app| app.tokens.clone())
        .unwrap_or_else(AppTokens::generate);
    let data_dir = root_canon.join("data");
    let relative_path = match channel {
        AppChannel::Release => format!("apps/{dir_name}"),
        AppChannel::Dev => format!("tasks/{}/apps/{dir_name}", task_id.unwrap_or_default()),
    };
    let builtin =
        channel == AppChannel::Release && builtin_marker_valid(&root_canon, &parsed.manifest.id);
    // A broken logo never blocks the install or start: record a diagnostic and
    // leave `logo` empty so clients fall back to the `icon` emoji.
    let mut logo_rev = None;
    if let Some(logo_path) = parsed.manifest.logo.as_deref() {
        match crate::logo::load_logo(&app_canon, logo_path) {
            Ok(asset) => logo_rev = Some(asset.rev),
            Err(reason) => diagnostics.push(AppDiagnostic {
                path: format!("{relative}/app/{logo_path}"),
                key: Some(key.as_string()),
                message: format!("logo ignored: {reason}; the app keeps its icon"),
            }),
        }
    }
    let app = Arc::new(InstalledApp {
        key: key.clone(),
        manifest: parsed.manifest,
        channel,
        task_id,
        root_dir: root_canon,
        app_dir: app_canon,
        data_dir,
        relative_path,
        diagnostics: parsed.diagnostics,
        tokens,
        builtin,
        logo_rev,
    });
    scanned.insert(key, app);
}

/// Discover the manifest ids provided by the bundled `built-in-apps` tree.
/// Only manifest-valid bundles with a directory name matching their id count.
fn discover_trusted_builtin_ids(builtin_dir: &Path) -> std::collections::BTreeSet<String> {
    let mut ids = std::collections::BTreeSet::new();
    let Ok(entries) = std::fs::read_dir(builtin_dir) else {
        return ids;
    };
    for entry in entries.flatten() {
        if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            continue;
        }
        let Some(dir_name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let manifest_path = entry.path().join("app").join("app.json");
        let Ok(parsed) = manifest::read_manifest_file(&manifest_path, Some(AppChannel::Release))
        else {
            continue;
        };
        if parsed.manifest.id == dir_name {
            ids.insert(parsed.manifest.id);
        }
    }
    ids
}

/// Marker file written only by the built-in seed step.
pub(crate) const BUILTIN_MARKER: &str = ".builtin";

/// Whether `root` carries a host-written built-in marker matching `id`.
/// Legacy `builtin\n` markers are accepted for already-seeded apps.
pub(crate) fn builtin_marker_valid(root: &Path, id: &str) -> bool {
    let Ok(raw) = std::fs::read_to_string(root.join(BUILTIN_MARKER)) else {
        return false;
    };
    let trimmed = raw.trim();
    trimmed == "builtin" || trimmed == format!("builtin\n{id}") || trimmed == "builtin\n"
}

/// Copy/upgrade bundled `built-in-apps/{id}/app/` trees into `release_root`.
/// Never overwrites a pre-existing app without the `.builtin` marker and never
/// touches `data/`. Returns diagnostics for skipped collisions or bad bundles.
fn sync_builtin_apps(builtin_dir: &Path, release_root: &Path) -> Vec<AppDiagnostic> {
    let mut diagnostics = Vec::new();
    let Ok(entries) = std::fs::read_dir(builtin_dir) else {
        return diagnostics;
    };
    let mut bundles: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false))
        .map(|entry| entry.path())
        .collect();
    bundles.sort();
    for bundle in bundles {
        let source_app = bundle.join("app");
        let manifest_path = source_app.join("app.json");
        if !manifest_path.is_file() {
            continue;
        }
        let parsed = match manifest::read_manifest_file(&manifest_path, Some(AppChannel::Release)) {
            Ok(parsed) => parsed,
            Err(error) => {
                diagnostics.push(AppDiagnostic {
                    path: format!(
                        "{}/app/app.json",
                        bundle
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    ),
                    key: None,
                    message: format!("built-in app bundle is invalid: {}", error.message),
                });
                continue;
            }
        };
        let id = parsed.manifest.id.clone();
        let bundled_version = parsed.manifest.version.clone();
        let dir_name = bundle
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if dir_name != id {
            diagnostics.push(AppDiagnostic {
                path: format!("{dir_name}/app/app.json"),
                key: None,
                message: format!(
                    "built-in app directory {dir_name:?} does not match manifest id {id:?}"
                ),
            });
            continue;
        }
        let target = release_root.join(&id);
        let marker = target.join(BUILTIN_MARKER);
        let installed_manifest = target.join("app").join("app.json");
        let target_exists = std::fs::symlink_metadata(&target).is_ok();
        if target_exists && !marker.is_file() {
            diagnostics.push(AppDiagnostic {
                path: format!("apps/{id}/app/app.json"),
                key: Some(AppKey::release(&id).as_string()),
                message: format!(
                    "built-in app {id:?} {bundled_version} was not seeded: an app with the same id already exists and is not marked .builtin"
                ),
            });
            continue;
        }
        if target_exists {
            let installed_version = manifest::read_manifest_file(&installed_manifest, None)
                .map(|parsed| parsed.manifest.version)
                .unwrap_or_default();
            if !version_is_newer(&bundled_version, &installed_version) {
                continue;
            }
            tracing::info!(
                app = %id,
                from = %installed_version,
                to = %bundled_version,
                "upgrading built-in app"
            );
        } else {
            tracing::info!(
                app = %id,
                version = %bundled_version,
                "seeding built-in app"
            );
        }
        if let Err(error) = install_bundled_app(&source_app, &target) {
            diagnostics.push(AppDiagnostic {
                path: format!("apps/{id}/app/app.json"),
                key: Some(AppKey::release(&id).as_string()),
                message: format!("seed built-in app {id:?}: {}", error.message),
            });
        }
    }
    retire_removed_builtins(builtin_dir, release_root);
    diagnostics
}

/// Drop previously seeded `.builtin` apps that are no longer in the bundled
/// tree (for example the retired Speech `tts` app). Runs before apps start.
/// Skips when the bundle list is empty so a missing resources dir cannot wipe
/// every installed built-in.
fn retire_removed_builtins(builtin_dir: &Path, release_root: &Path) {
    let trusted = discover_trusted_builtin_ids(builtin_dir);
    if trusted.is_empty() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(release_root) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            continue;
        }
        let Some(id) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if trusted.contains(&id) {
            continue;
        }
        if !builtin_marker_valid(&entry.path(), &id) {
            continue;
        }
        tracing::info!(app = %id, "retiring built-in app no longer in the bundle");
        if let Err(error) = std::fs::remove_dir_all(entry.path()) {
            tracing::warn!(app = %id, "failed to retire built-in app: {error}");
        }
    }
}

/// Compare dotted numeric versions (`0.2.0` > `0.1.9`). Non-numeric suffixes
/// are compared lexically as a fallback segment.
fn version_is_newer(bundled: &str, installed: &str) -> bool {
    let parse = |raw: &str| -> Vec<String> {
        raw.trim()
            .split(['.', '-', '+'])
            .map(|part| part.trim().to_string())
            .collect()
    };
    let left = parse(bundled);
    let right = parse(installed);
    for index in 0..left.len().max(right.len()) {
        let a = left.get(index).map(String::as_str).unwrap_or("0");
        let b = right.get(index).map(String::as_str).unwrap_or("0");
        if a == b {
            continue;
        }
        match (a.parse::<u64>(), b.parse::<u64>()) {
            (Ok(a), Ok(b)) => return a > b,
            _ => return a > b,
        }
    }
    false
}

/// Atomically replace `target/app` with `source_app`, preserving `data/` and
/// writing the `.builtin` marker. Only the app tree is touched.
fn install_bundled_app(source_app: &Path, target: &Path) -> Result<(), AppError> {
    let parent = target
        .parent()
        .ok_or_else(|| AppError::new(codes::INVALID_ARGUMENTS, "invalid built-in target"))?;
    std::fs::create_dir_all(parent).map_err(|error| AppError::io("create release root", error))?;
    let staging = parent.join(format!(
        ".builtin-staging-{}-{}",
        target
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "app".into()),
        uuid::Uuid::new_v4().simple()
    ));
    let staging_app = staging.join("app");
    let cleanup = || {
        let _ = std::fs::remove_dir_all(&staging);
    };
    if let Err(error) = std::fs::create_dir_all(&staging_app)
        .map_err(|error| AppError::io("create built-in staging directory", error))
        .and_then(|_| crate::package::copy_tree(source_app, &staging_app))
    {
        cleanup();
        return Err(error);
    }
    if target.exists() {
        std::fs::create_dir_all(target.join("data"))
            .map_err(|error| AppError::io("create built-in data directory", error))?;
        let old_app = target.join("app");
        let trash = parent.join(format!(
            ".builtin-trash-{}-{}",
            target
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "app".into()),
            uuid::Uuid::new_v4().simple()
        ));
        if old_app.exists() {
            if let Err(error) = std::fs::rename(&old_app, &trash) {
                cleanup();
                return Err(AppError::io("move old built-in app aside", error));
            }
        }
        match std::fs::rename(&staging_app, &old_app) {
            Ok(()) => {
                let _ = std::fs::remove_dir_all(&trash);
                let _ = std::fs::remove_dir_all(&staging);
            }
            Err(error) => {
                if trash.exists() {
                    let _ = std::fs::rename(&trash, &old_app);
                }
                cleanup();
                return Err(AppError::io("commit built-in app", error));
            }
        }
    } else {
        std::fs::rename(&staging_app, target.join("app")).or_else(|error| {
            if staging_app.exists() {
                // Target root must exist before renaming app into it.
                std::fs::create_dir_all(target)
                    .map_err(|create| AppError::io("create built-in root", create))?;
                std::fs::rename(&staging_app, target.join("app"))
                    .map_err(|_| AppError::io("commit built-in app", error))
            } else {
                Err(AppError::io("commit built-in app", error))
            }
        })?;
        std::fs::create_dir_all(target.join("data"))
            .map_err(|error| AppError::io("create built-in data directory", error))?;
        let _ = std::fs::remove_dir_all(&staging);
    }
    std::fs::write(target.join(BUILTIN_MARKER), b"builtin\n")
        .map_err(|error| AppError::io("write .builtin marker", error))?;
    let manifest_id = std::fs::read_to_string(target.join("app").join("app.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|value| {
            value
                .get("id")
                .and_then(|id| id.as_str())
                .map(str::to_string)
        })
        .unwrap_or_default();
    if !manifest_id.is_empty() {
        std::fs::write(
            target.join(BUILTIN_MARKER),
            format!("builtin\n{manifest_id}\n"),
        )
        .map_err(|error| AppError::io("write .builtin marker", error))?;
    }
    Ok(())
}

/// Parse one app skill file (or directory holding `SKILL.md`) contained in the
/// app root. Paths are canonicalized and checked against the app directory.
fn load_app_skill(app: &InstalledApp, relative: &str) -> Result<AppSkillCapability, AppError> {
    let mut path = manifest::resolve_inside(&app.app_dir, relative, "skills[]")?;
    if path.is_dir() {
        path = manifest::resolve_inside(
            &app.app_dir,
            &format!("{}/SKILL.md", relative.trim_end_matches(['/', '\\'])),
            "skills[]",
        )?;
    }
    if !path.is_file() {
        return Err(AppError::new(
            codes::PATH_ESCAPE,
            format!("skill path {relative:?} is not a readable file"),
        ));
    }
    let raw = std::fs::read_to_string(&path)
        .map_err(|error| AppError::io(format!("read {}", path.display()), error))?;
    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = normalized.split_inclusive('\n');
    let first = lines.next().unwrap_or_default();
    if first.trim_end_matches('\n') != "---" {
        return Err(AppError::invalid_manifest(format!(
            "skill {relative:?} frontmatter must start with ---"
        )));
    }
    let mut yaml = String::new();
    let mut closed = false;
    for line in lines.by_ref() {
        if line.trim_end_matches('\n') == "---" {
            closed = true;
            break;
        }
        yaml.push_str(line);
    }
    if !closed {
        return Err(AppError::invalid_manifest(format!(
            "skill {relative:?} frontmatter has no closing ---"
        )));
    }
    let body: String = lines.collect::<String>().trim().to_string();
    let frontmatter: Value = yaml_serde::from_str(&yaml)
        .map_err(|error| AppError::invalid_manifest(format!("skill {relative:?}: {error}")))?;
    let object = frontmatter.as_object().ok_or_else(|| {
        AppError::invalid_manifest(format!("skill {relative:?} frontmatter must be an object"))
    })?;
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| AppError::invalid_manifest(format!("skill {relative:?} requires name")))?
        .to_string();
    if !name
        .chars()
        .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
        || name.starts_with('-')
        || name.ends_with('-')
        || name.contains("--")
    {
        return Err(AppError::invalid_manifest(format!(
            "skill {relative:?} name {name:?} must be lowercase letters/digits separated by single hyphens"
        )));
    }
    let description = object
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|description| !description.is_empty())
        .ok_or_else(|| {
            AppError::invalid_manifest(format!("skill {relative:?} requires description"))
        })?
        .to_string();
    let when_to_use = object
        .get("whenToUse")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    Ok(AppSkillCapability {
        skill_uri: format!("app://{}/{}", app.key.as_string(), name),
        name,
        description,
        content: body,
        when_to_use,
        relative_path: relative.replace('\\', "/"),
    })
}

#[cfg(test)]
mod tests {
    use super::{issue_or_reuse_mcp_token, version_is_newer, McpTokenBinding};
    use crate::AppKey;
    use std::collections::HashMap;

    #[test]
    fn builtin_browser_patch_is_newer_than_previous_seed() {
        assert!(version_is_newer("0.2.2", "0.2.1"));
        assert!(!version_is_newer("0.2.1", "0.2.2"));
        assert!(!version_is_newer("0.2.2", "0.2.2"));
        assert!(version_is_newer("0.2.0", "0.1.9"));
        assert!(version_is_newer("0.4.0", "0.3.0"));
        assert!(version_is_newer("0.3.0", "0.2.0"));
        assert!(version_is_newer("0.2.0", "0.1.0"));
    }

    #[test]
    fn mcp_token_snapshots_reuse_the_live_binding() {
        let key = AppKey::Release {
            id: "browser".into(),
        };
        let mut tokens = HashMap::new();
        let first = issue_or_reuse_mcp_token(&mut tokens, &key, "browser", 36, 1);
        let second = issue_or_reuse_mcp_token(&mut tokens, &key, "browser", 36, 1);
        assert_eq!(first, second);
        assert_eq!(tokens.len(), 1);

        let other_task = issue_or_reuse_mcp_token(&mut tokens, &key, "browser", 37, 1);
        assert_ne!(first, other_task);
        assert_eq!(tokens.len(), 2);

        let rotated = issue_or_reuse_mcp_token(&mut tokens, &key, "browser", 36, 2);
        assert_ne!(first, rotated);
        assert!(!tokens.contains_key(&first));
        assert_eq!(tokens.len(), 1);
        assert_eq!(
            tokens.get(&rotated),
            Some(&McpTokenBinding {
                key,
                server: "browser".into(),
                task_id: 36,
                generation: 2,
            })
        );
    }
}
