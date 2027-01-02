//! Core integration for the standalone `xgrass-app` platform: shared manager,
//! app MCP handle registry, worker capability injection and the worker tool
//! backend. Core (not `xgrass-app`) owns harness MCP managers and worker
//! scheduling.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::broadcast;

use xgrass_app::{
    AppActivityCall, AppChannel, AppConfig, AppError, AppExportResult, AppHostApi, AppKey,
    AppKnowledgeHost, AppLibraryHost, AppListPayload, AppManager, AppOpenRecord, AppPtyAttachment,
    AppPtyHost, AppPtyOutput, AppPtySession, AppPtySessionInfo, AppScheduleHost, AppStatus,
    AppSummary, AppTasksHost, HostApiRequest, HostKind, LibraryHostRequest, TaskContext,
};
use xgrass_harness::llm::{ContentBlock, ToolSchema};
use xgrass_harness::mcp::{
    McpEvent, McpEventSink, McpManager as HarnessMcp, McpServerConfig, McpTransport,
};
use xgrass_harness::pty::{
    pty_mcp_tool_names, PtyManager, PtyMcpProvider, PtyOwner, PtySession, RawOutputEvent,
};
use xgrass_harness::skills::Skill;
use xgrass_harness::tool::{DynamicTools, Tool, ToolContext, ToolOutcome};
use xgrass_harness::tools::app::AppBackend;

use crate::config::Config;
use crate::events::ChatEvent;
use crate::runtime::{find_executable, RuntimeLayout};
use crate::sandbox_host::SandboxedEnv;

/// One harness MCP manager for a running app's prefixed stdio servers.
struct AppMcpEntry {
    manager: Arc<HarnessMcp>,
    servers: Vec<String>,
}

/// Per-worker-turn capabilities contributed by currently running apps that
/// are visible to the task. Built once before `assemble_worker_pipeline`, so
/// starting an app mid-turn affects only the next worker turn.
pub(crate) struct WorkerAppInjection {
    pub(crate) skills: Vec<Skill>,
    pub(crate) providers: Vec<Arc<dyn DynamicTools>>,
    pub(crate) allowed_mcp: Vec<String>,
    /// Public worker tool name → `mcp__{server}__{tool}` on a running app.
    pub(crate) aliases: Vec<(String, String)>,
}

impl WorkerAppInjection {
    pub(crate) fn empty() -> Self {
        Self {
            skills: Vec::new(),
            providers: Vec::new(),
            allowed_mcp: Vec::new(),
            aliases: Vec::new(),
        }
    }

    pub(crate) fn has_alias(&self, name: &str) -> bool {
        self.aliases.iter().any(|(public, _)| public == name)
    }
}

/// Shared app platform runtime owned by `ChatService`, rebuilt runtime keeps
/// using the same manager and MCP registry.
pub(crate) struct AppRuntime {
    pub(crate) manager: Arc<AppManager>,
    mcp: Mutex<HashMap<AppKey, AppMcpEntry>>,
    events: crate::events::ChatEventBus,
    pty: RwLock<Option<Arc<PtyManager>>>,
    /// Tool names reported for running app MCP servers, surfaced in settings.
    loaded_mcp_tools: Arc<Mutex<BTreeMap<String, Vec<String>>>>,
    /// One shared knowledge-base state for worker tools, compaction and the
    /// Library host. `None` when initialization failed (artifacts stay usable).
    kb_shared: Option<Arc<crate::kb::KbShared>>,
    kb_error: Option<String>,
    /// Host Library bridge attached to the manager.
    library: Arc<crate::library_host::LibraryHost>,
    /// Host Knowledge bridge attached to the manager.
    knowledge: Arc<crate::knowledge_host::KnowledgeHost>,
    /// Cross-task delivered artifact catalog.
    artifacts: Result<Arc<crate::artifacts::ArtifactStore>, String>,
    /// Host Browser bridge (local Chrome/Edge CDP); attached when available.
    browser_host: RwLock<Option<Arc<crate::browser_host::BrowserHost>>>,
    /// Host Tasks bridge (read-only cross-session snapshot + invalidations).
    tasks_host: RwLock<Option<Arc<crate::tasks_host::TasksHost>>>,
    /// Host Schedule bridge (shared schedule store + focus MCP).
    schedule_host: RwLock<Option<Arc<crate::schedule_host::ScheduleHost>>>,
    /// Host TTS bridge (on-device mili-tts).
    tts_host: RwLock<Option<Arc<crate::tts_host::TtsHost>>>,
    /// Host ONNX Runtime session pool (SenseVoice ASR in v1).
    onnx_host: RwLock<Option<Arc<crate::onnx_host::OnnxHost>>>,
    /// True after the user (or a tool) manually stops the Browser app while
    /// automation is enabled; autostart must not silently restart it.
    browser_autostart_suppressed: std::sync::atomic::AtomicBool,
    host_api: Arc<CoreHostApi>,
}

impl AppRuntime {
    pub(crate) async fn new(
        config: &Config,
        events: impl Into<crate::events::ChatEventBus>,
    ) -> Result<Arc<Self>, String> {
        let events = events.into();
        let release_root = config.app_release_root()?;
        let layout = RuntimeLayout::for_data_dir(&config.data_dir);
        let python = layout.python().is_file().then(|| layout.python());
        let node = find_executable(&layout.node_dir, "node");
        let git = find_executable(&layout.git_dir, "git");
        let mut app_config = AppConfig::new(release_root, config.workdir.clone())
            .with_interpreters(python, node)
            .with_git(git);
        if let Some(dir) = builtin_apps_dir() {
            app_config = app_config.with_builtin_apps(dir);
        }
        let manager = AppManager::start_with_gateway(app_config)
            .await
            .map_err(|error| format!("start app manager: {error}"))?;
        // One shared KB state per data root: worker tools, compaction
        // archiving and the Library UI all wrap the same mutex/connection.
        let (kb_shared, kb_error) =
            match crate::kb::KbShared::open_with_app_migration(&config.data_dir) {
                Ok(shared) => (Some(shared), None),
                Err(error) => {
                    tracing::warn!("open shared knowledge base: {error}");
                    (None, Some(error.to_string()))
                }
            };
        let artifacts: Result<Arc<crate::artifacts::ArtifactStore>, String> =
            crate::artifacts::ArtifactStore::open(&config.data_dir)
                .map(Arc::new)
                .map_err(|error| error.to_string());
        if let Err(error) = &artifacts {
            tracing::warn!("open artifact catalog: {error}");
        }
        let host_kb_error = if kb_shared.is_none() {
            Some(
                kb_error
                    .clone()
                    .unwrap_or_else(|| "knowledge base is not initialized".into()),
            )
        } else {
            None
        };
        let library = Arc::new(crate::library_host::LibraryHost::new(
            artifacts.clone(),
            config.workdir.clone(),
        ));
        manager.attach_library(library.clone());
        let knowledge = Arc::new(crate::knowledge_host::KnowledgeHost::new(
            None,
            host_kb_error,
            artifacts.clone(),
            config.workdir.clone(),
        ));
        manager.attach_knowledge(knowledge.clone());
        let host_api = Arc::new(CoreHostApi {
            manager: manager.clone(),
            events: events.clone(),
            tasks: RwLock::new(None),
            library: RwLock::new(Some(library.clone() as Arc<dyn AppLibraryHost>)),
            knowledge: RwLock::new(Some(knowledge.clone() as Arc<dyn AppKnowledgeHost>)),
            schedule: RwLock::new(None),
            conversation: RwLock::new(None),
            pty: RwLock::new(None),
            browser: RwLock::new(None),
            approvals: RwLock::new(None),
            approval_broker: Arc::new(AppApprovalBroker::default()),
            onnx: RwLock::new(None),
            tts: RwLock::new(None),
        });
        manager.attach_host_api(host_api.clone());
        // Built-in autostart happens only after host bridges are attached; the
        // chat runtime calls `autostart` once PTY and settings are ready.
        Ok(Arc::new(Self {
            manager,
            mcp: Mutex::new(HashMap::new()),
            events,
            pty: RwLock::new(None),
            loaded_mcp_tools: Arc::new(Mutex::new(BTreeMap::new())),
            kb_shared,
            kb_error,
            library,
            knowledge,
            artifacts,
            browser_host: RwLock::new(None),
            tasks_host: RwLock::new(None),
            schedule_host: RwLock::new(None),
            tts_host: RwLock::new(None),
            onnx_host: RwLock::new(None),
            browser_autostart_suppressed: std::sync::atomic::AtomicBool::new(false),
            host_api,
        }))
    }

    /// Attach the chat approval registry used by the generic
    /// `approval.request` Host API capability.
    pub(crate) fn set_approval_registry(&self, approvals: crate::chat::ApprovalRegistry) {
        *self.host_api.approvals.write().expect("approvals lock") = Some(approvals);
    }

    pub(crate) fn kb_shared(&self) -> Option<Arc<crate::kb::KbShared>> {
        self.kb_shared.clone()
    }

    pub(crate) fn kb_error(&self) -> Option<&str> {
        self.kb_error.as_deref()
    }

    pub(crate) fn artifact_store(&self) -> Option<Arc<crate::artifacts::ArtifactStore>> {
        self.artifacts.as_ref().ok().cloned()
    }

    pub(crate) fn artifact_error(&self) -> Option<&str> {
        self.artifacts.as_ref().err().map(String::as_str)
    }

    pub(crate) fn library_host(&self) -> Arc<crate::library_host::LibraryHost> {
        self.library.clone()
    }

    /// Publish the current runtime's KB wrapper so Library host requests use
    /// up-to-date model deps over the shared on-disk state.
    pub(crate) fn set_library_kb(
        &self,
        kb: Option<Arc<crate::kb::KbService>>,
        error: Option<String>,
    ) {
        self.knowledge.set_kb(kb, error);
        self.library.set_artifacts(
            self.artifact_store(),
            self.artifact_error().map(str::to_string),
        );
        self.knowledge.set_artifacts(
            self.artifact_store(),
            self.artifact_error().map(str::to_string),
        );
    }

    pub(crate) fn knowledge_host(&self) -> Arc<crate::knowledge_host::KnowledgeHost> {
        self.knowledge.clone()
    }

    pub(crate) fn update_workdir(&self, workdir: &Path) {
        self.library.set_workdir(workdir);
        self.knowledge.set_workdir(workdir);
    }

    pub(crate) fn set_browser_host(&self, host: Arc<crate::browser_host::BrowserHost>) {
        *self.browser_host.write().expect("browser host lock") = Some(host.clone());
        *self
            .host_api
            .browser
            .write()
            .expect("host api browser lock") = Some(host);
    }

    pub(crate) fn browser_host(&self) -> Option<Arc<crate::browser_host::BrowserHost>> {
        self.browser_host.read().expect("browser host lock").clone()
    }

    /// Mount the read-only Tasks bridge before built-ins autostart. Rebuilds
    /// reuse the same host and event subscription, updating session paths and
    /// clearing cached checklists instead of attaching a second listener.
    pub(crate) fn mount_tasks_host(
        &self,
        data_dir: &Path,
        workdir: &Path,
        classes: crate::agent_class::ClassStore,
    ) {
        let existing = self.tasks_host.read().expect("tasks host lock").clone();
        if let Some(host) = existing {
            host.update_config(data_dir, workdir);
            host.attach_artifacts(self.artifact_store());
            host.warm_board();
            return;
        }
        let host = Arc::new(crate::tasks_host::TasksHost::new(
            classes,
            data_dir.to_path_buf(),
            workdir.to_path_buf(),
            self.events.clone(),
        ));
        host.attach_artifacts(self.artifact_store());
        host.warm_board();
        self.manager.attach_tasks(host.clone());
        *self.host_api.tasks.write().expect("host api tasks lock") =
            Some(host.clone() as Arc<dyn AppTasksHost>);
        *self.tasks_host.write().expect("tasks host lock") = Some(host);
    }

    pub(crate) fn tasks_host(&self) -> Option<Arc<crate::tasks_host::TasksHost>> {
        self.tasks_host.read().expect("tasks host lock").clone()
    }

    /// Mount the Schedule bridge before built-ins autostart. Rebuilds reuse the
    /// same host and event subscription.
    pub(crate) fn mount_schedule_host(&self, schedules: crate::schedule::ScheduleStore) {
        if self
            .schedule_host
            .read()
            .expect("schedule host lock")
            .is_some()
        {
            return;
        }
        let host = Arc::new(crate::schedule_host::ScheduleHost::new(
            schedules,
            self.events.clone(),
        ));
        self.manager.attach_schedule(host.clone());
        *self
            .host_api
            .schedule
            .write()
            .expect("host api schedule lock") = Some(host.clone() as Arc<dyn AppScheduleHost>);
        *self.schedule_host.write().expect("schedule host lock") = Some(host);
    }

    pub(crate) fn schedule_host(&self) -> Option<Arc<crate::schedule_host::ScheduleHost>> {
        self.schedule_host
            .read()
            .expect("schedule host lock")
            .clone()
    }

    pub(crate) fn set_schedule_runtime(
        &self,
        runtime: Arc<dyn crate::schedule_host::ScheduleRuntime>,
    ) {
        if let Some(host) = self.schedule_host() {
            host.set_runtime(runtime);
        }
    }

    pub(crate) fn mount_tts_host(
        &self,
        cache_dir: PathBuf,
        settings: Arc<std::sync::RwLock<crate::settings::Settings>>,
        db: crate::db::Db,
    ) {
        if self.tts_host.read().expect("tts host lock").is_some() {
            return;
        }
        let host = Arc::new(crate::tts_host::TtsHost::new(
            cache_dir,
            settings,
            db,
            self.events.clone(),
        ));
        self.manager.attach_tts(host.clone());
        *self.tts_host.write().expect("tts host lock") = Some(host.clone());
        *self.host_api.tts.write().expect("tts host api lock") = Some(host);
    }

    pub(crate) fn tts_host(&self) -> Option<Arc<crate::tts_host::TtsHost>> {
        self.tts_host.read().expect("tts host lock").clone()
    }

    pub(crate) fn mount_onnx_host(&self) {
        if self.onnx_host.read().expect("onnx host lock").is_some() {
            return;
        }
        let host = Arc::new(crate::onnx_host::OnnxHost::new());
        *self.onnx_host.write().expect("onnx host lock") = Some(host.clone());
        *self.host_api.onnx.write().expect("onnx host api lock") = Some(host);
    }

    pub(crate) fn onnx_host(&self) -> Option<Arc<crate::onnx_host::OnnxHost>> {
        self.onnx_host.read().expect("onnx host lock").clone()
    }

    pub(crate) fn set_conversation_api(&self, api: Arc<dyn ConversationApi>) {
        *self
            .host_api
            .conversation
            .write()
            .expect("conversation lock") = Some(api);
    }

    /// Release the worker Browser tabs/subscriptions for a task that has
    /// finished, failed or was cancelled. User tabs are untouched.
    pub(crate) async fn release_browser_task(&self, task_id: i64) {
        if let Some(host) = self.browser_host() {
            host.release_task_now(task_id).await;
        }
    }

    /// Start installed built-in apps in dependency order after all host
    /// bridges are attached. Failures are isolated and logged. A manually
    /// stopped Browser app stays stopped until explicitly started again or
    /// automation is toggled off and on.
    pub(crate) async fn autostart(&self, start_browser: bool) {
        let start_browser = start_browser
            && !self
                .browser_autostart_suppressed
                .load(std::sync::atomic::Ordering::SeqCst);
        let failures = self.manager.autostart_builtins(start_browser).await;
        for (key, message) in failures {
            tracing::warn!(app = %key, "autostart built-in app failed: {message}");
        }
    }

    pub(crate) fn reset_browser_autostart(&self) {
        self.browser_autostart_suppressed
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// Attach the shared harness PTY manager once `build_runtime` has created
    /// it. Enables the Terminal gateway WebSocket and app-scoped session cleanup.
    pub(crate) fn attach_pty(&self, pty: Arc<PtyManager>) {
        *self.pty.write().expect("pty lock") = Some(pty.clone());
        *self.host_api.pty.write().expect("host api pty lock") = Some(pty.clone());
        self.manager
            .attach_pty(Arc::new(HarnessPtyHost { manager: pty }));
    }

    pub(crate) fn list(&self) -> AppListPayload {
        self.manager.list()
    }

    /// Start an app if needed and return its gateway URL.
    ///
    /// Launchpad / client RPC (`source = None`) starts the process on the
    /// host and returns the record so *this* client can open a page. It does
    /// not broadcast `app-open`; other connected clients keep their own UI.
    /// Worker `app open` (`source = Some("worker")`) still emits so a client
    /// can show an agent-requested app. Failures never emit.
    pub(crate) async fn open_app(
        &self,
        key: &AppKey,
        source: Option<&str>,
    ) -> Result<AppOpenRecord, AppError> {
        self.start_app(key).await?;
        if source.is_some() {
            self.show_running_app(key, source)
        } else {
            self.manager.open_record(key)
        }
    }

    /// Ask the host UI to show an already running app without starting or
    /// restarting anything. Used by Terminal create/write display feedback.
    pub(crate) fn show_running_app(
        &self,
        key: &AppKey,
        source: Option<&str>,
    ) -> Result<AppOpenRecord, AppError> {
        show_running_app_record(&self.manager, &self.events, key, source)
    }

    fn mcp_event_sink(&self) -> McpEventSink {
        let events = self.events.clone();
        let loaded = self.loaded_mcp_tools.clone();
        Arc::new(move |event: McpEvent| match event {
            McpEvent::ToolsLoaded { server, tools } => {
                loaded
                    .lock()
                    .expect("loaded mcp lock")
                    .insert(server.clone(), tools.clone());
                let _ = events.send(ChatEvent::McpToolsLoaded { server, tools });
            }
            McpEvent::Failed { server, message } => {
                let _ = events.send(ChatEvent::Error {
                    message: format!("MCP {server}: {message}"),
                    log_path: None,
                });
            }
        })
    }

    /// Build the next worker turn's app skills/MCP providers. Existing MCP
    /// handles for a running app are reused across turns; stopped apps are
    /// revoked by the state listener and are absent from the capability
    /// snapshot, so the next turn stops seeing them. `command: "host"` servers
    /// are injected as in-process `DynamicTools` (for example the Terminal
    /// app's `app-terminal-pty`).
    pub(crate) fn worker_injection(
        &self,
        task_id: i64,
        class_mcp: &[String],
    ) -> WorkerAppInjection {
        let settings = Arc::new(RwLock::new(crate::settings::Settings::default()));
        self.worker_injection_for(task_id, "", &[], class_mcp, settings)
    }

    /// Trusted worker-turn injection: carries the task name, the class tool
    /// opt-ins (for the Browser pseudo tool `browser`) and the live settings
    /// handle so every browser tool call re-checks authorization.
    pub(crate) fn worker_injection_for(
        &self,
        task_id: i64,
        task_name: &str,
        class_tools: &[String],
        class_mcp: &[String],
        settings: Arc<RwLock<crate::settings::Settings>>,
    ) -> WorkerAppInjection {
        let capabilities = self.manager.worker_capabilities(task_id);
        let mut injection = WorkerAppInjection::empty();
        let mut seen_skills = BTreeSet::new();
        for capability in &capabilities {
            for skill in &capability.skills {
                if !seen_skills.insert(skill.name.clone()) {
                    continue;
                }
                injection.skills.push(Skill {
                    name: skill.name.clone(),
                    description: skill.description.clone(),
                    content: skill.content.clone(),
                    file_path: PathBuf::from(&skill.skill_uri),
                    when_to_use: skill.when_to_use.clone(),
                    disable_model_invocation: false,
                    user_invocable: true,
                    metadata: BTreeMap::new(),
                });
            }
        }
        let pty = self.pty.read().expect("pty lock").clone();
        let mut used: BTreeSet<String> = class_mcp.iter().cloned().collect();
        let mut registry = self.mcp.lock().expect("app mcp lock");
        for capability in &capabilities {
            if capability.mcp.is_empty() {
                continue;
            }
            let has_host = capability
                .mcp
                .iter()
                .any(|server| server.command.trim() == "host");
            if has_host {
                if let Some(old) = registry.remove(&capability.key) {
                    remove_loaded_tools(&self.loaded_mcp_tools, &old.servers);
                    retire_mcp(old.manager);
                }
                let mut stdio_servers = Vec::new();
                let mut configs = Vec::new();
                for server in &capability.mcp {
                    if !mcp_allowed_for_worker(server, class_tools, &settings) {
                        continue;
                    }
                    let name = unique_server_name(capability, &server.name, &mut used);
                    if server.command.trim() == "host" {
                        match server.host_kind {
                            Some(HostKind::Pty) => {
                                let Some(pty) = pty.as_ref() else {
                                    tracing::warn!(
                                        app = %capability.key,
                                        mcp = %name,
                                        "host PTY bridge is not attached; skipping host MCP server"
                                    );
                                    continue;
                                };
                                let provider = Arc::new(PtyMcpProvider::new(
                                    pty.clone(),
                                    capability.key.as_string(),
                                    name.clone(),
                                    self.manager.workdir(),
                                ));
                                let tools = provider.tool_names();
                                self.register_host_provider(
                                    &mut injection,
                                    capability,
                                    name,
                                    tools,
                                    true,
                                    provider,
                                );
                            }
                            Some(HostKind::Library) => {
                                if !self.manager.has_library_host() {
                                    tracing::warn!(
                                        app = %capability.key,
                                        mcp = %name,
                                        "host Library bridge is not attached; skipping host MCP server"
                                    );
                                    continue;
                                }
                                let provider = Arc::new(crate::library_host::LibraryMcpProvider {
                                    manager: self.manager.clone(),
                                    app_key: capability.key.clone(),
                                    server: name.clone(),
                                });
                                let tools = provider.tool_names();
                                self.register_host_provider(
                                    &mut injection,
                                    capability,
                                    name,
                                    tools,
                                    false,
                                    provider,
                                );
                            }
                            Some(HostKind::Knowledge) => {
                                if !self.manager.has_knowledge_host() {
                                    tracing::warn!(
                                        app = %capability.key,
                                        mcp = %name,
                                        "host Knowledge bridge is not attached; skipping host MCP server"
                                    );
                                    continue;
                                }
                                let provider =
                                    Arc::new(crate::knowledge_host::KnowledgeMcpProvider {
                                        manager: self.manager.clone(),
                                        app_key: capability.key.clone(),
                                        server: name.clone(),
                                        knowledge: self.knowledge.clone(),
                                    });
                                let tools = provider.tool_names();
                                self.register_host_provider(
                                    &mut injection,
                                    capability,
                                    name,
                                    tools,
                                    false,
                                    provider,
                                );
                            }
                            Some(HostKind::Tts) => {
                                let Some(tts_host) = self.tts_host() else {
                                    tracing::warn!(
                                        app = %capability.key,
                                        mcp = %name,
                                        "host TTS bridge is not attached; skipping host MCP server"
                                    );
                                    continue;
                                };
                                if !self.manager.has_tts_host() {
                                    tracing::warn!(
                                        app = %capability.key,
                                        mcp = %name,
                                        "host TTS bridge is not attached to the manager; skipping host MCP server"
                                    );
                                    continue;
                                }
                                let provider = Arc::new(crate::tts_host::TtsMcpProvider {
                                    manager: self.manager.clone(),
                                    app_key: capability.key.clone(),
                                    server: name.clone(),
                                    tts_host,
                                    events: self.events.clone(),
                                });
                                let tools = provider.tool_names();
                                self.register_host_provider(
                                    &mut injection,
                                    capability,
                                    name,
                                    tools,
                                    false,
                                    provider,
                                );
                            }
                            Some(HostKind::Schedule) => {
                                let Some(schedule_host) = self.schedule_host() else {
                                    tracing::warn!(
                                        app = %capability.key,
                                        mcp = %name,
                                        "host Schedule bridge is not attached; skipping host MCP server"
                                    );
                                    continue;
                                };
                                if !self.manager.has_schedule_host() {
                                    tracing::warn!(
                                        app = %capability.key,
                                        mcp = %name,
                                        "host Schedule bridge is not attached to the manager; skipping host MCP server"
                                    );
                                    continue;
                                }
                                let provider =
                                    Arc::new(crate::schedule_host::ScheduleMcpProvider {
                                        manager: self.manager.clone(),
                                        app_key: capability.key.clone(),
                                        server: name.clone(),
                                        schedule_host,
                                        events: self.events.clone(),
                                    });
                                let tools = provider.tool_names();
                                self.register_host_provider(
                                    &mut injection,
                                    capability,
                                    name,
                                    tools,
                                    false,
                                    provider,
                                );
                            }
                            Some(HostKind::Tasks) => {
                                let Some(tasks) = self.tasks_host() else {
                                    tracing::warn!(
                                        app = %capability.key,
                                        mcp = %name,
                                        "host Tasks bridge is not attached; skipping host MCP server"
                                    );
                                    continue;
                                };
                                if !self.manager.has_tasks_host() {
                                    tracing::warn!(
                                        app = %capability.key,
                                        mcp = %name,
                                        "host Tasks bridge is not attached to the manager; skipping host MCP server"
                                    );
                                    continue;
                                }
                                let provider = Arc::new(crate::tasks_host::TasksMcpProvider {
                                    manager: self.manager.clone(),
                                    app_key: capability.key.clone(),
                                    server: name.clone(),
                                    tasks,
                                    events: self.events.clone(),
                                });
                                let tools = provider.tool_names();
                                self.register_host_provider(
                                    &mut injection,
                                    capability,
                                    name,
                                    tools,
                                    false,
                                    provider,
                                );
                            }
                            Some(HostKind::Browser) => {
                                match self.browser_mcp_provider(
                                    &capability.key,
                                    &name,
                                    task_id,
                                    task_name,
                                    class_tools,
                                    &settings,
                                ) {
                                    Some((provider, tools)) => {
                                        self.register_host_provider(
                                            &mut injection,
                                            capability,
                                            name,
                                            tools,
                                            false,
                                            provider,
                                        );
                                    }
                                    None => {
                                        tracing::warn!(
                                            app = %capability.key,
                                            mcp = %name,
                                            task = task_id,
                                            "host Browser bridge is not attached or browser automation is disabled; skipping host MCP server"
                                        );
                                    }
                                }
                            }
                            None => {
                                tracing::warn!(
                                    app = %capability.key,
                                    mcp = %name,
                                    "host MCP server has no validated host capability kind; skipping"
                                );
                            }
                        }
                    } else {
                        record_aliases(&mut injection, server, &name);
                        stdio_servers.push(name.clone());
                        configs.push(mcp_capability_config(name, server));
                    }
                }
                if !configs.is_empty() {
                    let manager = Arc::new(HarnessMcp::new(configs, self.mcp_event_sink()));
                    let provider = manager.dynamic_provider_for(stdio_servers.clone());
                    registry.insert(
                        capability.key.clone(),
                        AppMcpEntry {
                            manager,
                            servers: stdio_servers.clone(),
                        },
                    );
                    injection.providers.push(self.observe_provider(
                        &capability.key,
                        stdio_servers.clone(),
                        false,
                        provider,
                    ));
                    injection.allowed_mcp.extend(stdio_servers);
                }
                continue;
            }
            // Reuse a cached manager unless its server names collide with this
            // turn's class/app servers (for example after a class edit).
            if let Some(entry) = registry.get(&capability.key) {
                let all_allowed = capability
                    .mcp
                    .iter()
                    .all(|server| mcp_allowed_for_worker(server, class_tools, &settings));
                if all_allowed && entry.servers.iter().all(|name| !used.contains(name)) {
                    for name in &entry.servers {
                        used.insert(name.clone());
                    }
                    for (server, name) in capability.mcp.iter().zip(entry.servers.iter()) {
                        record_aliases(&mut injection, server, name);
                    }
                    let provider = entry.manager.dynamic_provider_for(entry.servers.clone());
                    injection.providers.push(self.observe_provider(
                        &capability.key,
                        entry.servers.clone(),
                        false,
                        provider,
                    ));
                    injection.allowed_mcp.extend(entry.servers.iter().cloned());
                    continue;
                }
                if let Some(old) = registry.remove(&capability.key) {
                    remove_loaded_tools(&self.loaded_mcp_tools, &old.servers);
                    retire_mcp(old.manager);
                }
            }
            let mut servers = Vec::new();
            let mut configs = Vec::new();
            for server in &capability.mcp {
                if !mcp_allowed_for_worker(server, class_tools, &settings) {
                    continue;
                }
                let name = unique_server_name(capability, &server.name, &mut used);
                record_aliases(&mut injection, server, &name);
                servers.push(name.clone());
                configs.push(mcp_capability_config(name, server));
            }
            if configs.is_empty() {
                continue;
            }
            let manager = Arc::new(HarnessMcp::new(configs, self.mcp_event_sink()));
            let provider = manager.dynamic_provider_for(servers.clone());
            registry.insert(
                capability.key.clone(),
                AppMcpEntry {
                    manager,
                    servers: servers.clone(),
                },
            );
            injection.providers.push(self.observe_provider(
                &capability.key,
                servers.clone(),
                false,
                provider,
            ));
            injection.allowed_mcp.extend(servers);
        }
        injection
    }

    fn register_host_provider(
        &self,
        injection: &mut WorkerAppInjection,
        capability: &xgrass_app::AppCapabilities,
        name: String,
        tools: Vec<String>,
        terminal: bool,
        provider: Arc<dyn DynamicTools>,
    ) {
        self.loaded_mcp_tools
            .lock()
            .expect("loaded mcp lock")
            .insert(name.clone(), tools.clone());
        let _ = self.events.send(ChatEvent::McpToolsLoaded {
            server: name.clone(),
            tools,
        });
        injection.providers.push(self.observe_provider(
            &capability.key,
            vec![name.clone()],
            terminal,
            provider,
        ));
        injection.allowed_mcp.push(name);
    }

    /// Build the task-scoped host Browser MCP provider when the host bridge is
    /// attached and automation is enabled for this run/task.
    #[allow(clippy::too_many_arguments)]
    fn browser_mcp_provider(
        &self,
        app_key: &AppKey,
        server: &str,
        task_id: i64,
        task_name: &str,
        class_tools: &[String],
        settings: &Arc<RwLock<crate::settings::Settings>>,
    ) -> Option<(Arc<dyn DynamicTools>, Vec<String>)> {
        let authorized = class_tools
            .iter()
            .any(|tool| tool == crate::capability::BROWSER_TOOL);
        if !authorized || !settings.read().expect("settings lock").browser_enabled() {
            return None;
        }
        let host = self.browser_host()?;
        let provider = Arc::new(crate::browser_mcp::BrowserMcpProvider::new(
            self.manager.clone(),
            app_key.clone(),
            host,
            task_id,
            task_name.to_string(),
            server.to_string(),
            settings.clone(),
            authorized,
        ));
        let tools = provider.tool_names();
        Some((provider as Arc<dyn DynamicTools>, tools))
    }

    /// Wrap one app capability's dynamic tools with bounded activity events.
    /// Ownership comes from the real `AppKey` capability, never from parsing
    /// MCP names. Only this app's non-`load_tools` tools are proxied.
    fn observe_provider(
        &self,
        key: &AppKey,
        servers: Vec<String>,
        terminal: bool,
        inner: Arc<dyn DynamicTools>,
    ) -> Arc<dyn DynamicTools> {
        Arc::new(ActivityDynamicTools {
            inner,
            ctx: Arc::new(ActivityToolContext {
                manager: self.manager.clone(),
                events: self.events.clone(),
                pty: self.pty.read().expect("pty lock").clone(),
                app_key: key.clone(),
            }),
            servers,
            terminal,
        })
    }

    /// Revoke one app's MCP availability and close its handles. Called before
    /// stopping an app and whenever the manager reports it stopped/removed.
    pub(crate) async fn revoke_mcp(&self, key: &AppKey) {
        let entry = {
            let mut registry = self.mcp.lock().expect("app mcp lock");
            registry.remove(key)
        };
        if let Some(entry) = entry {
            remove_loaded_tools(&self.loaded_mcp_tools, &entry.servers);
            let _ = tokio::time::timeout(Duration::from_secs(3), entry.manager.shutdown()).await;
        }
    }

    pub(crate) async fn clear_mcp(&self) {
        let entries: Vec<AppMcpEntry> = {
            let mut registry = self.mcp.lock().expect("app mcp lock");
            registry.drain().map(|(_, entry)| entry).collect()
        };
        self.loaded_mcp_tools
            .lock()
            .expect("loaded mcp lock")
            .clear();
        for entry in entries {
            let _ = tokio::time::timeout(Duration::from_secs(3), entry.manager.shutdown()).await;
        }
    }

    /// Drop handles for apps that are no longer running after a catalog change,
    /// leaving other running apps' handles untouched.
    pub(crate) fn prune_mcp(&self) {
        let running: BTreeSet<AppKey> = self
            .manager
            .list()
            .apps
            .into_iter()
            .filter(|app| app.status == AppStatus::Running)
            .filter_map(|app| AppKey::parse(&app.key).ok())
            .collect();
        let stale: Vec<AppMcpEntry> = {
            let mut registry = self.mcp.lock().expect("app mcp lock");
            let keys: Vec<AppKey> = registry
                .keys()
                .filter(|key| !running.contains(*key))
                .cloned()
                .collect();
            keys.into_iter()
                .filter_map(|key| registry.remove(&key))
                .collect()
        };
        for entry in stale {
            remove_loaded_tools(&self.loaded_mcp_tools, &entry.servers);
            retire_mcp(entry.manager);
        }
    }

    /// Running apps' MCP servers, tool names and skills for settings `meta()`.
    pub(crate) fn meta_capabilities(&self) -> (Vec<Value>, Vec<String>, Vec<Value>) {
        let capabilities = self.manager.capabilities_for_task(None);
        let loaded = self
            .loaded_mcp_tools
            .lock()
            .expect("loaded mcp lock")
            .clone();
        let mut servers = Vec::new();
        let mut tools: Vec<String> = Vec::new();
        let mut skills = Vec::new();
        for capability in &capabilities {
            let app_key = capability.key.as_string();
            for skill in &capability.skills {
                skills.push(json!({
                    "name": skill.name,
                    "description": skill.description,
                    "path": skill.skill_uri,
                    "disableModelInvocation": false,
                    "source": "app",
                    "appKey": app_key,
                    "appName": capability.app_name,
                }));
            }
            for server in &capability.mcp {
                let name = format!("app-{}-{}", capability.app_id, server.name);
                let host = server.command.trim() == "host";
                let http = server.http.is_some();
                if host {
                    let names = match server.host_kind {
                        Some(HostKind::Pty) => pty_mcp_tool_names(&name),
                        Some(HostKind::Library)
                        | Some(HostKind::Tasks)
                        | Some(HostKind::Knowledge)
                        | Some(HostKind::Schedule) => {
                            vec![format!("mcp__{name}__focus")]
                        }
                        Some(HostKind::Tts) => vec![
                            format!("mcp__{name}__voices"),
                            format!("mcp__{name}__ensure"),
                            format!("mcp__{name}__speak"),
                            format!("mcp__{name}__focus"),
                        ],
                        Some(HostKind::Browser) => {
                            crate::browser_host::browser_mcp_tool_names(&name)
                        }
                        None => Vec::new(),
                    };
                    for tool in names {
                        if !tools.contains(&tool) {
                            tools.push(tool);
                        }
                    }
                } else if let Some(list) = loaded.get(&name) {
                    for tool in list {
                        if !tools.contains(tool) {
                            tools.push(tool.clone());
                        }
                    }
                }
                servers.push(json!({
                    "name": name,
                    "transport": if host { "host" } else if http { "http" } else { "stdio" },

                    "enabled": true,
                    "command": server.command,
                    "args": server.args,
                    "env": [],
                    "url": server.http.as_ref().map(|http| http.url.clone()),
                    "headers": [],
                    "error": Value::Null,
                    "source": "app",
                    "appKey": app_key,
                    "appName": capability.app_name,
                }));
            }
        }
        (servers, tools, skills)
    }

    /// MCP server names owned by currently running apps (read-only in settings).
    pub(crate) fn app_mcp_server_names(&self) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        for capability in self.manager.capabilities_for_task(None) {
            for server in capability.mcp {
                names.insert(format!("app-{}-{}", capability.app_id, server.name));
            }
        }
        names
    }

    /// Skill names provided by currently running apps (read-only in settings).
    pub(crate) fn app_skill_names(&self) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        for capability in self.manager.capabilities_for_task(None) {
            for skill in capability.skills {
                names.insert(skill.name);
            }
        }
        names
    }

    pub(crate) fn spawn_revoke_mcp(self: &Arc<Self>, key: AppKey) {
        let runtime = self.clone();
        tokio::spawn(async move {
            runtime.revoke_mcp(&key).await;
        });
    }

    pub(crate) async fn stop_app(&self, key: &AppKey) -> Result<AppSummary, AppError> {
        self.revoke_mcp(key).await;
        if key == &AppKey::release("browser") {
            self.browser_autostart_suppressed
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        self.manager.stop(key).await
    }

    pub(crate) async fn uninstall_app(
        &self,
        key: &AppKey,
        purge_data: bool,
    ) -> Result<AppSummary, AppError> {
        self.revoke_mcp(key).await;
        self.manager.uninstall(key, purge_data).await
    }

    pub(crate) async fn start_app(&self, key: &AppKey) -> Result<AppSummary, AppError> {
        let summary = self.manager.get(key)?;
        if key == &AppKey::release("browser") {
            self.reset_browser_autostart();
        }
        if summary.status == AppStatus::Running {
            return Ok(summary);
        }
        // The built-in Browser app must never report running when no valid
        // local Edge/Chrome engine exists; report a recoverable structured
        // error instead.
        if summary.id == "browser" && key.task_id().is_none() {
            let Some(host) = self.browser_host() else {
                return Err(AppError::new(
                    crate::browser::BROWSER_NOT_INSTALLED,
                    "local browser engine bridge is not available",
                ));
            };
            let status = host.status_view();
            if status.get("ready").and_then(Value::as_bool) != Some(true) {
                return Err(AppError::new(
                    crate::browser::BROWSER_NOT_INSTALLED,
                    status
                        .get("reason")
                        .and_then(Value::as_str)
                        .unwrap_or("no supported local Microsoft Edge or Google Chrome was found")
                        .to_string(),
                ));
            }
        }
        // A stopped/reinstalled app must not reuse a stale MCP manager built
        // with older credentials.
        self.revoke_mcp(key).await;
        self.manager.start(key).await
    }

    pub(crate) async fn shutdown(&self) {
        self.clear_mcp().await;
        self.manager.shutdown().await;
    }
}

/// Chat-side conversation actions an app may request (reminders, composer).
pub(crate) trait ConversationApi: Send + Sync {
    fn deliver(&self, body: Value) -> Result<Value, AppError>;
    fn draft(&self, text: &str) -> Result<Value, AppError>;
}

/// Generic Host API dispatcher for capabilities that have no app-specific
/// business logic in the host: `ui.show` and `ui.focus` let a running app
/// service ask the UI to surface its own panel and publish a focus intent for
/// an app-owned entity. The host only validates scope/format (the app key
/// comes from the authenticated service token, never from the request body).
struct CoreHostApi {
    manager: Arc<AppManager>,
    events: crate::events::ChatEventBus,
    tasks: RwLock<Option<Arc<dyn AppTasksHost>>>,
    library: RwLock<Option<Arc<dyn AppLibraryHost>>>,
    knowledge: RwLock<Option<Arc<dyn AppKnowledgeHost>>>,
    schedule: RwLock<Option<Arc<dyn AppScheduleHost>>>,
    conversation: RwLock<Option<Arc<dyn ConversationApi>>>,
    pty: RwLock<Option<Arc<PtyManager>>>,
    browser: RwLock<Option<Arc<crate::browser_host::BrowserHost>>>,
    approvals: RwLock<Option<crate::chat::ApprovalRegistry>>,
    approval_broker: Arc<AppApprovalBroker>,
    onnx: RwLock<Option<Arc<crate::onnx_host::OnnxHost>>>,
    tts: RwLock<Option<Arc<crate::tts_host::TtsHost>>>,
}

/// Result of one `approval.request` Host API call, shared with duplicate
/// in-flight requests carrying the same id and content.
#[derive(Debug, Clone)]
struct ApprovalOutcome {
    /// `allow` or `deny`; errors are carried separately.
    decision: String,
    error: Option<(String, String)>,
}

struct PendingApproval {
    fingerprint: String,
    generation: u64,
    operation_digest: String,
    receiver: tokio::sync::watch::Receiver<Option<ApprovalOutcome>>,
}

/// Dedupe / rate-limit state for generic `approval.request`. The broker is
/// scoped to one `CoreHostApi` (one harness process), never persisted.
#[derive(Default)]
struct AppApprovalBroker {
    pending: Mutex<HashMap<(String, String), PendingApproval>>,
    completed: Mutex<HashMap<(String, String), (String, ApprovalOutcome)>>,
    rates: Mutex<HashMap<String, Vec<std::time::Instant>>>,
}

const APP_APPROVAL_TIMEOUT: Duration = Duration::from_secs(120);
const APP_APPROVAL_RATE_LIMIT: usize = 20;
const APP_APPROVAL_WINDOW: Duration = Duration::from_secs(60);
const APP_APPROVAL_MAX_SUMMARY: usize = 512;
const APP_APPROVAL_MAX_DETAILS: usize = 4096;

/// Cancellation-safe cleanup for one pending chat approval card. Dropping the
/// future (client disconnect, app stop, host shutdown) removes the registry
/// entry, dismisses the live card and wakes duplicate waiters.
struct ApprovalCleanupGuard {
    registry: crate::chat::ApprovalRegistry,
    events: crate::events::ChatEventBus,
    chat_request_id: String,
    sender: tokio::sync::watch::Sender<Option<ApprovalOutcome>>,
    broker: Arc<AppApprovalBroker>,
    broker_key: (String, String),
    fingerprint: String,
}

impl Drop for ApprovalCleanupGuard {
    fn drop(&mut self) {
        if self.sender.borrow().is_some() {
            return;
        }
        self.registry
            .lock()
            .expect("approvals lock")
            .remove(&self.chat_request_id);
        self.events.remove_approval(&self.chat_request_id);
        let _ = self.events.send(crate::events::ChatEvent::ApprovalDismiss {
            request_id: self.chat_request_id.clone(),
        });
        let outcome = ApprovalOutcome {
            decision: "deny".into(),
            error: Some((
                "APPROVAL_DENIED".into(),
                "approval request was cancelled".into(),
            )),
        };
        let _ = self.sender.send(Some(outcome));
        if let Ok(mut pending) = self.broker.pending.lock() {
            if pending
                .get(&self.broker_key)
                .is_some_and(|entry| entry.fingerprint == self.fingerprint)
            {
                pending.remove(&self.broker_key);
            }
        }
    }
}

struct ParsedApprovalRequest {
    request_id: String,
    generation: u64,
    action: String,
    summary: String,
    details: String,
    operation_digest: String,
}

fn is_approval_token_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b':')
}

fn parse_approval_request(body: &Value) -> Result<ParsedApprovalRequest, AppError> {
    let Some(object) = body.as_object() else {
        return Err(AppError::new(
            xgrass_app::codes::INVALID_ARGUMENTS,
            "approval.request body must be an object",
        ));
    };
    if let Some(unknown) = object.keys().find(|name| {
        !matches!(
            name.as_str(),
            "requestId" | "generation" | "action" | "summary" | "details" | "operationDigest"
        )
    }) {
        return Err(AppError::new(
            xgrass_app::codes::INVALID_ARGUMENTS,
            format!("unknown approval.request field {unknown:?}"),
        ));
    }
    let request_id = object
        .get("requestId")
        .and_then(Value::as_str)
        .filter(|value| {
            !value.is_empty() && value.len() <= 128 && value.bytes().all(is_approval_token_char)
        })
        .ok_or_else(|| {
            AppError::new(
                xgrass_app::codes::INVALID_ARGUMENTS,
                "requestId must be 1-128 identifier characters",
            )
        })?
        .to_string();
    let generation = object
        .get("generation")
        .and_then(Value::as_u64)
        .filter(|value| *value > 0)
        .ok_or_else(|| {
            AppError::new(
                xgrass_app::codes::INVALID_ARGUMENTS,
                "generation must be a positive integer",
            )
        })?;
    let action = object
        .get("action")
        .and_then(Value::as_str)
        .filter(|value| {
            !value.is_empty()
                && value.len() <= 64
                && value
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
        })
        .ok_or_else(|| {
            AppError::new(
                xgrass_app::codes::INVALID_ARGUMENTS,
                "action must be a lowercase identifier up to 64 chars",
            )
        })?
        .to_string();
    let summary = object
        .get("summary")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| {
            !value.is_empty()
                && value.chars().count() <= APP_APPROVAL_MAX_SUMMARY
                && !value
                    .chars()
                    .any(|c| c.is_control() && c != '\n' && c != '\t')
        })
        .ok_or_else(|| {
            AppError::new(
                xgrass_app::codes::INVALID_ARGUMENTS,
                "summary must be non-empty plain text up to 512 chars",
            )
        })?
        .to_string();
    let details = match object.get("details") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(value)) => {
            if value.chars().count() > APP_APPROVAL_MAX_DETAILS
                || value
                    .chars()
                    .any(|c| c.is_control() && c != '\n' && c != '\t' && c != '\r')
            {
                return Err(AppError::new(
                    xgrass_app::codes::INVALID_ARGUMENTS,
                    "details must be plain text up to 4096 chars",
                ));
            }
            value.clone()
        }
        Some(_) => {
            return Err(AppError::new(
                xgrass_app::codes::INVALID_ARGUMENTS,
                "details must be a string",
            ))
        }
    };
    let operation_digest = object
        .get("operationDigest")
        .and_then(Value::as_str)
        .filter(|value| {
            (32..=128).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_hexdigit())
        })
        .ok_or_else(|| {
            AppError::new(
                xgrass_app::codes::INVALID_ARGUMENTS,
                "operationDigest must be a 32-128 char hex digest",
            )
        })?
        .to_string();
    Ok(ParsedApprovalRequest {
        request_id,
        generation,
        action,
        summary,
        details,
        operation_digest,
    })
}

impl CoreHostApi {
    fn require_local_models_onnx(
        &self,
        key: &AppKey,
    ) -> Result<Arc<crate::onnx_host::OnnxHost>, AppError> {
        if key.id() != "local-models" || !self.manager.is_trusted_builtin_release(key) {
            return Err(AppError::new(
                xgrass_app::codes::UNAUTHORIZED,
                "onnx.load/unload is only available to release:local-models",
            ));
        }
        self.onnx
            .read()
            .expect("onnx host lock")
            .clone()
            .ok_or_else(|| {
                AppError::new(
                    xgrass_app::codes::SERVICE_FAILED,
                    "onnx host is not attached",
                )
            })
    }

    fn require_local_models_tts(
        &self,
        key: &AppKey,
    ) -> Result<Arc<crate::tts_host::TtsHost>, AppError> {
        if key.id() != "local-models" || !self.manager.is_trusted_builtin_release(key) {
            return Err(AppError::new(
                xgrass_app::codes::UNAUTHORIZED,
                "tts.load/unload/voice is only available to release:local-models",
            ));
        }
        self.tts
            .read()
            .expect("tts host lock")
            .clone()
            .ok_or_else(|| {
                AppError::new(
                    xgrass_app::codes::SERVICE_FAILED,
                    "tts host is not attached",
                )
            })
    }

    async fn handle_onnx_load(&self, key: &AppKey, body: &Value) -> Result<Value, AppError> {
        let host = self.require_local_models_onnx(key)?;
        let data_dir = self.manager.data_dir(key)?;
        host.load(&data_dir, body).await
    }

    async fn handle_onnx_unload(&self, key: &AppKey, body: &Value) -> Result<Value, AppError> {
        let host = self.require_local_models_onnx(key)?;
        host.unload(body).await
    }

    async fn handle_tts_load(&self, key: &AppKey, body: &Value) -> Result<Value, AppError> {
        let host = self.require_local_models_tts(key)?;
        let data_dir = self.manager.data_dir(key)?;
        host.load(&data_dir, body).await
    }

    async fn handle_tts_unload(&self, key: &AppKey, body: &Value) -> Result<Value, AppError> {
        let host = self.require_local_models_tts(key)?;
        host.unload(body).await
    }

    async fn handle_tts_status(&self, key: &AppKey) -> Result<Value, AppError> {
        let host = self.require_local_models_tts(key)?;
        Ok(host.status_value().await)
    }

    async fn handle_tts_set_voice(&self, key: &AppKey, body: &Value) -> Result<Value, AppError> {
        let voice = body
            .get("voice")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                AppError::new(xgrass_app::codes::INVALID_ARGUMENTS, "voice is required")
            })?;
        let host = self.require_local_models_tts(key)?;
        let mix = body.get("mix");
        let (voice, mix) = host.set_voice_config(voice, mix)?;
        Ok(json!({ "voice": voice, "mix": mix.to_json() }))
    }

    async fn handle_approval_request(&self, key: &AppKey, body: &Value) -> Result<Value, AppError> {
        if !self.manager.is_trusted_builtin_release(key) {
            return Err(AppError::new(
                xgrass_app::codes::UNAUTHORIZED,
                "approval.request is only available to trusted built-in release apps",
            ));
        }
        let Some(parsed) = body.as_object().map(|_| parse_approval_request(body)) else {
            return Err(AppError::new(
                xgrass_app::codes::INVALID_ARGUMENTS,
                "approval.request body must be an object",
            ));
        };
        let parsed = parsed?;
        let current_generation = self
            .manager
            .run_generation(key)
            .ok_or_else(|| AppError::new(xgrass_app::codes::APP_STOPPED, "app is not running"))?;
        if parsed.generation != current_generation {
            return Err(AppError::new(
                xgrass_app::codes::INVALID_ARGUMENTS,
                "approval.request generation does not match the running generation",
            ));
        }
        let approvals = self
            .approvals
            .read()
            .expect("approvals lock")
            .clone()
            .ok_or_else(|| {
                AppError::new(
                    xgrass_app::codes::SERVICE_FAILED,
                    "approval channel is not available",
                )
            })?;
        let summary = self.manager.get(key)?;
        let app_key = key.as_string();
        let broker_key = (app_key.clone(), parsed.request_id.clone());
        let fingerprint = format!(
            "{}\n{}\n{}\n{}\n{}",
            parsed.generation,
            parsed.action,
            parsed.summary,
            parsed.details,
            parsed.operation_digest
        );

        // Duplicate while pending: share the same outcome without a second
        // chat card. Different content under the same id is rejected.
        let shared_receiver = {
            let pending = self.approval_broker.pending.lock().expect("approval lock");
            if let Some(existing) = pending.get(&broker_key) {
                if existing.fingerprint != fingerprint
                    || existing.generation != current_generation
                    || existing.operation_digest != parsed.operation_digest
                {
                    return Err(AppError::new(
                        xgrass_app::codes::CONFLICT,
                        "requestId already used with different approval content",
                    ));
                }
                Some(existing.receiver.clone())
            } else {
                None
            }
        };
        if let Some(mut receiver) = shared_receiver {
            let outcome = wait_shared_approval(&mut receiver).await?;
            return outcome_to_result(
                &parsed.request_id,
                parsed.generation,
                &parsed.operation_digest,
                &app_key,
                &summary,
                &outcome,
            );
        }
        {
            let completed = self
                .approval_broker
                .completed
                .lock()
                .expect("approval lock");
            if let Some((existing_fingerprint, outcome)) = completed.get(&broker_key) {
                if existing_fingerprint != &fingerprint {
                    return Err(AppError::new(
                        xgrass_app::codes::CONFLICT,
                        "requestId already used with different approval content",
                    ));
                }
                return outcome_to_result(
                    &parsed.request_id,
                    parsed.generation,
                    &parsed.operation_digest,
                    &app_key,
                    &summary,
                    outcome,
                );
            }
        }
        // Rate limit new popups per app within a sliding window.
        {
            let mut rates = self
                .approval_broker
                .rates
                .lock()
                .expect("approval rate lock");
            let now = std::time::Instant::now();
            let entries = rates.entry(app_key.clone()).or_default();
            entries.retain(|at| now.duration_since(*at) < APP_APPROVAL_WINDOW);
            if entries.len() >= APP_APPROVAL_RATE_LIMIT {
                return Err(AppError::new(
                    xgrass_app::codes::RATE_LIMITED,
                    "too many approval requests; try again later",
                ));
            }
            entries.push(now);
        }

        let (sender, receiver) = tokio::sync::watch::channel(None);
        self.approval_broker
            .pending
            .lock()
            .expect("approval lock")
            .insert(
                broker_key.clone(),
                PendingApproval {
                    fingerprint: fingerprint.clone(),
                    generation: parsed.generation,
                    operation_digest: parsed.operation_digest.clone(),
                    receiver,
                },
            );
        let chat_request_id = format!("app:{}:{}", app_key, parsed.request_id);
        let (decision_tx, decision_rx) = tokio::sync::oneshot::channel();
        approvals
            .lock()
            .expect("approvals lock")
            .insert(chat_request_id.clone(), decision_tx);
        let justification = if parsed.details.is_empty() {
            parsed.summary.clone()
        } else {
            format!("{}\n\n{}", parsed.summary, parsed.details)
        };
        let _ = self.events.send(crate::events::ChatEvent::ApprovalAsk {
            request_id: chat_request_id.clone(),
            tool_name: format!("{} - {}", summary.name, parsed.action),
            permissions: parsed.action.clone(),
            justification,
            command: None,
            rememberable: false,
            task_id: None,
        });
        let guard = ApprovalCleanupGuard {
            registry: approvals.clone(),
            events: self.events.clone(),
            chat_request_id: chat_request_id.clone(),
            sender: sender.clone(),
            broker: self.approval_broker.clone(),
            broker_key: broker_key.clone(),
            fingerprint: fingerprint.clone(),
        };
        let outcome = {
            let mut decision_rx = decision_rx;
            let deadline = tokio::time::Instant::now() + APP_APPROVAL_TIMEOUT;
            let mut ticker = tokio::time::interval(Duration::from_millis(200));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    decision = &mut decision_rx => {
                        match decision {
                            Ok(decision) => {
                                let allowed = decision.allowed();
                                let still_same = self.manager.run_generation(key)
                                    == Some(parsed.generation);
                                break if still_same {
                                    ApprovalOutcome {
                                        decision: if allowed { "allow".into() } else { "deny".into() },
                                        error: None,
                                    }
                                } else {
                                    ApprovalOutcome {
                                        decision: "deny".into(),
                                        error: Some((
                                            xgrass_app::codes::APP_STOPPED.into(),
                                            "app generation changed while awaiting approval".into(),
                                        )),
                                    }
                                };
                            }
                            Err(_) => {
                                break ApprovalOutcome {
                                    decision: "deny".into(),
                                    error: Some((
                                        "APPROVAL_DENIED".into(),
                                        "approval request was cancelled".into(),
                                    )),
                                };
                            }
                        }
                    }
                    _ = ticker.tick() => {
                        if self.manager.run_generation(key) != Some(parsed.generation) {
                            break ApprovalOutcome {
                                decision: "deny".into(),
                                error: Some((
                                    xgrass_app::codes::APP_STOPPED.into(),
                                    "app stopped while awaiting approval".into(),
                                )),
                            };
                        }
                    }
                    _ = tokio::time::sleep_until(deadline) => {
                        break ApprovalOutcome {
                            decision: "deny".into(),
                            error: Some((
                                "APPROVAL_TIMEOUT".into(),
                                "approval request timed out".into(),
                            )),
                        };
                    }
                }
            }
        };
        // Normal completion: remove the registry entry (if still present),
        // dismiss the card, publish the outcome and clear pending state.
        approvals
            .lock()
            .expect("approvals lock")
            .remove(&chat_request_id);
        self.events.remove_approval(&chat_request_id);
        let _ = self.events.send(crate::events::ChatEvent::ApprovalDismiss {
            request_id: chat_request_id.clone(),
        });
        let _ = sender.send(Some(outcome.clone()));
        {
            let mut pending = self.approval_broker.pending.lock().expect("approval lock");
            if pending
                .get(&broker_key)
                .is_some_and(|entry| entry.fingerprint == fingerprint)
            {
                pending.remove(&broker_key);
            }
        }
        {
            let mut completed = self
                .approval_broker
                .completed
                .lock()
                .expect("approval lock");
            if completed.len() >= 512 {
                completed.clear();
            }
            completed.insert(broker_key, (fingerprint, outcome.clone()));
        }
        // The guard now only sees an already-removed entry; disarm it by
        // dropping after clearing state (Drop is idempotent).
        drop(guard);
        outcome_to_result(
            &parsed.request_id,
            parsed.generation,
            &parsed.operation_digest,
            &app_key,
            &summary,
            &outcome,
        )
    }
}

fn outcome_to_result(
    request_id: &str,
    generation: u64,
    operation_digest: &str,
    app_key: &str,
    summary: &AppSummary,
    outcome: &ApprovalOutcome,
) -> Result<Value, AppError> {
    if let Some((code, message)) = &outcome.error {
        return Err(AppError::new(code.clone(), message.clone()));
    }
    Ok(json!({
        "requestId": request_id,
        "generation": generation,
        "operationDigest": operation_digest,
        "decision": outcome.decision,
        "app": { "key": app_key, "id": summary.id, "name": summary.name },
    }))
}

async fn wait_shared_approval(
    receiver: &mut tokio::sync::watch::Receiver<Option<ApprovalOutcome>>,
) -> Result<ApprovalOutcome, AppError> {
    let wait = async {
        loop {
            if let Some(outcome) = receiver.borrow().clone() {
                return outcome;
            }
            if receiver.changed().await.is_err() {
                return ApprovalOutcome {
                    decision: "deny".into(),
                    error: Some((
                        "APPROVAL_DENIED".into(),
                        "approval request was cancelled".into(),
                    )),
                };
            }
        }
    };
    match tokio::time::timeout(Duration::from_secs(125), wait).await {
        Ok(outcome) => {
            if let Some((code, message)) = &outcome.error {
                return Err(AppError::new(code.clone(), message.clone()));
            }
            Ok(outcome)
        }
        Err(_) => Err(AppError::new(
            "APPROVAL_TIMEOUT",
            "approval request timed out",
        )),
    }
}

impl AppHostApi for CoreHostApi {
    fn handle<'a>(
        &'a self,
        app_key: &'a str,
        request: HostApiRequest,
    ) -> xgrass_app::HostFuture<'a, Result<Value, AppError>> {
        Box::pin(async move {
            let key = AppKey::parse(app_key)?;
            match request.capability.as_str() {
                "onnx.load" => {
                    require_method(&request.method, "POST")?;
                    self.handle_onnx_load(&key, &request.body).await
                }
                "onnx.unload" => {
                    require_method(&request.method, "POST")?;
                    self.handle_onnx_unload(&key, &request.body).await
                }
                "tts.load" => {
                    require_method(&request.method, "POST")?;
                    self.handle_tts_load(&key, &request.body).await
                }
                "tts.unload" => {
                    require_method(&request.method, "POST")?;
                    self.handle_tts_unload(&key, &request.body).await
                }
                "tts.voice" => {
                    if request.method == "GET" {
                        self.handle_tts_status(&key).await
                    } else {
                        require_method(&request.method, "POST")?;
                        self.handle_tts_set_voice(&key, &request.body).await
                    }
                }
                "approval.request" => {
                    require_method(&request.method, "POST")?;
                    self.handle_approval_request(&key, &request.body).await
                }
                "ui.show" => {
                    if request.method != "POST" {
                        return Err(AppError::new(
                            xgrass_app::codes::INVALID_ARGUMENTS,
                            "ui.show requires POST",
                        ));
                    }
                    let record =
                        show_running_app_record(&self.manager, &self.events, &key, Some("worker"))?;
                    Ok(json!({
                        "shown": true,
                        "key": record.app.key,
                    }))
                }
                "ui.focus" => {
                    if request.method != "POST" {
                        return Err(AppError::new(
                            xgrass_app::codes::INVALID_ARGUMENTS,
                            "ui.focus requires POST",
                        ));
                    }
                    let Some(object) = request.body.as_object() else {
                        return Err(AppError::new(
                            xgrass_app::codes::INVALID_ARGUMENTS,
                            "ui.focus body must be an object",
                        ));
                    };
                    if let Some(unknown) = object
                        .keys()
                        .find(|name| !matches!(name.as_str(), "kind" | "id"))
                    {
                        return Err(AppError::new(
                            xgrass_app::codes::INVALID_ARGUMENTS,
                            format!("unknown ui.focus field {unknown:?}"),
                        ));
                    }
                    let kind = object
                        .get("kind")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|kind| {
                            !kind.is_empty()
                                && kind.len() <= 32
                                && kind.bytes().all(|b| {
                                    b.is_ascii_lowercase()
                                        || b.is_ascii_digit()
                                        || b == b'_'
                                        || b == b'-'
                                })
                        })
                        .ok_or_else(|| {
                            AppError::new(
                                xgrass_app::codes::INVALID_ARGUMENTS,
                                "ui.focus kind must be a lowercase identifier",
                            )
                        })?;
                    let id = match object.get("id") {
                        None | Some(Value::Null) => "",
                        Some(Value::String(id)) if id.len() <= 160 => id.as_str(),
                        _ => {
                            return Err(AppError::new(
                                xgrass_app::codes::INVALID_ARGUMENTS,
                                "ui.focus id must be a string up to 160 chars",
                            ))
                        }
                    };
                    let seq = self.manager.publish_focus(&key, kind, id)?;
                    Ok(json!({ "seq": seq, "kind": kind, "id": id }))
                }
                "tasks.snapshot" => {
                    require_method(&request.method, "GET")?;
                    let host = self
                        .tasks
                        .read()
                        .expect("tasks lock")
                        .clone()
                        .ok_or_else(|| {
                            AppError::new(
                                xgrass_app::codes::SERVICE_FAILED,
                                "tasks snapshot is unavailable",
                            )
                        })?;
                    host.board(app_key).await
                }
                "tasks.events" => {
                    require_method(&request.method, "GET")?;
                    let host = self
                        .tasks
                        .read()
                        .expect("tasks lock")
                        .clone()
                        .ok_or_else(|| {
                            AppError::new(
                                xgrass_app::codes::SERVICE_FAILED,
                                "tasks events are unavailable",
                            )
                        })?;
                    let wait_ms = request
                        .query
                        .iter()
                        .find(|(name, _)| name == "waitMs" || name == "wait")
                        .and_then(|(_, value)| value.parse::<u64>().ok())
                        .unwrap_or(20_000)
                        .min(30_000);
                    let mut changes = host.subscribe_changes(app_key)?;
                    match tokio::time::timeout(
                        Duration::from_millis(wait_ms.max(1)),
                        changes.recv(),
                    )
                    .await
                    {
                        Ok(Ok(())) => Ok(json!({ "event": "change" })),
                        Ok(Err(_)) => Ok(json!({ "event": "idle" })),
                        Err(_) => Ok(json!({ "event": "idle" })),
                    }
                }
                "artifacts.handle" => {
                    require_method(&request.method, "POST")?;
                    let host = self
                        .library
                        .read()
                        .expect("library lock")
                        .clone()
                        .ok_or_else(|| {
                            AppError::new(
                                xgrass_app::codes::SERVICE_FAILED,
                                "artifact catalog is unavailable",
                            )
                        })?;
                    host.handle(app_key, parse_handle_request(&request.body)?)
                        .await
                }
                "documents.handle" => {
                    require_method(&request.method, "POST")?;
                    let host = self
                        .knowledge
                        .read()
                        .expect("knowledge lock")
                        .clone()
                        .ok_or_else(|| {
                            AppError::new(
                                xgrass_app::codes::SERVICE_FAILED,
                                "document index is unavailable",
                            )
                        })?;
                    host.handle(app_key, parse_handle_request(&request.body)?)
                        .await
                }
                "schedules.events" => {
                    require_method(&request.method, "GET")?;
                    let host = self
                        .schedule
                        .read()
                        .expect("schedule lock")
                        .clone()
                        .ok_or_else(|| {
                            AppError::new(
                                xgrass_app::codes::SERVICE_FAILED,
                                "schedule events are unavailable",
                            )
                        })?;
                    let wait_ms = request
                        .query
                        .iter()
                        .find(|(name, _)| name == "waitMs" || name == "wait")
                        .and_then(|(_, value)| value.parse::<u64>().ok())
                        .unwrap_or(20_000)
                        .min(30_000);
                    let mut changes = host.subscribe_changes(app_key)?;
                    match tokio::time::timeout(
                        Duration::from_millis(wait_ms.max(1)),
                        changes.recv(),
                    )
                    .await
                    {
                        Ok(Ok(())) => Ok(json!({ "event": "change" })),
                        Ok(Err(_)) => Ok(json!({ "event": "idle" })),
                        Err(_) => Ok(json!({ "event": "idle" })),
                    }
                }
                "schedules.handle" => {
                    require_method(&request.method, "POST")?;
                    let host = self
                        .schedule
                        .read()
                        .expect("schedule lock")
                        .clone()
                        .ok_or_else(|| {
                            AppError::new(
                                xgrass_app::codes::SERVICE_FAILED,
                                "schedule store is unavailable",
                            )
                        })?;
                    host.handle(app_key, parse_handle_request(&request.body)?)
                        .await
                }
                "conversation.deliver" => {
                    require_method(&request.method, "POST")?;
                    let api = self
                        .conversation
                        .read()
                        .expect("conversation lock")
                        .clone()
                        .ok_or_else(|| {
                            AppError::new(
                                xgrass_app::codes::SERVICE_FAILED,
                                "conversation delivery is unavailable",
                            )
                        })?;
                    api.deliver(request.body)
                }
                "conversation.draft" => {
                    require_method(&request.method, "POST")?;
                    let text = request
                        .body
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim();
                    if text.is_empty() {
                        return Err(AppError::new(
                            xgrass_app::codes::INVALID_ARGUMENTS,
                            "text is required",
                        ));
                    }
                    let api = self
                        .conversation
                        .read()
                        .expect("conversation lock")
                        .clone()
                        .ok_or_else(|| {
                            AppError::new(
                                xgrass_app::codes::SERVICE_FAILED,
                                "conversation draft is unavailable",
                            )
                        })?;
                    api.draft(text)
                }
                "pty.session" => {
                    require_method(&request.method, "POST")?;
                    let pty = self.pty.read().expect("pty lock").clone().ok_or_else(|| {
                        AppError::new(
                            xgrass_app::codes::SERVICE_FAILED,
                            "pty executor is unavailable",
                        )
                    })?;
                    handle_pty_session(&pty, app_key, self.manager.workdir(), &request.body)
                }
                "browser.tabs" => {
                    require_method(&request.method, "POST")?;
                    let host = self
                        .browser
                        .read()
                        .expect("browser lock")
                        .clone()
                        .ok_or_else(|| {
                            AppError::new(
                                xgrass_app::codes::SERVICE_FAILED,
                                "browser executor is unavailable",
                            )
                        })?;
                    handle_browser_tabs(&self.manager, app_key, host, &request.body).await
                }
                other => Err(AppError::new(
                    xgrass_app::codes::UNSUPPORTED,
                    format!("host capability {other:?} is not implemented"),
                )),
            }
        })
    }
}

fn require_method(method: &str, expected: &str) -> Result<(), AppError> {
    if method != expected {
        return Err(AppError::new(
            xgrass_app::codes::INVALID_ARGUMENTS,
            format!("this capability requires {expected}"),
        ));
    }
    Ok(())
}

fn handle_pty_session(
    pty: &Arc<PtyManager>,
    app_key: &str,
    cwd: PathBuf,
    body: &Value,
) -> Result<Value, AppError> {
    let action = body
        .get("action")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::new(xgrass_app::codes::INVALID_ARGUMENTS, "action is required"))?;
    let worker_session = |id: &str| -> Result<Arc<PtySession>, AppError> {
        let Some(session) = pty.get(id) else {
            return Err(AppError::new(
                "TERMINAL_NOT_FOUND",
                format!("unknown terminal session {id:?}"),
            ));
        };
        if session.is_user_owned() {
            return Err(AppError::new(
                "TERMINAL_FORBIDDEN",
                "the requested terminal session belongs to the user and is not accessible to workers",
            ));
        }
        if !matches!(
            session.owner(),
            PtyOwner::Worker {
                app_key: Some(owner)
            } if owner == app_key
        ) {
            return Err(AppError::new(
                "TERMINAL_NOT_FOUND",
                format!("unknown terminal session {id:?}"),
            ));
        }
        Ok(session)
    };
    match action {
        "create" => {
            let title = body.get("name").and_then(Value::as_str);
            let cwd = body
                .get("cwd")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .unwrap_or(cwd);
            let session = pty
                .open_worker(app_key, title, &cwd)
                .map_err(|error| AppError::new("TERMINAL_FAILED", error))?;
            Ok(json!({
                "sessionId": session.id(),
                "name": session.title(),
                "alive": session.is_alive(),
                "cwd": session.cwd().to_string_lossy().replace('\\', "/"),
                "createdAt": session.created_at(),
            }))
        }
        "list" => {
            let sessions: Vec<Value> = pty
                .list_worker_sessions(app_key)
                .iter()
                .map(|session| {
                    json!({
                        "sessionId": session.id(),
                        "name": session.title(),
                        "alive": session.is_alive(),
                        "cwd": session.cwd().to_string_lossy().replace('\\', "/"),
                        "totalLines": session.total_lines(),
                        "exitCode": Value::Null,
                    })
                })
                .collect();
            Ok(json!({ "sessions": sessions }))
        }
        "read" => {
            let id = body
                .get("sessionId")
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| {
                    AppError::new(
                        xgrass_app::codes::INVALID_ARGUMENTS,
                        "sessionId is required",
                    )
                })?;
            let session = worker_session(id)?;
            let from_line = body
                .get("fromLine")
                .and_then(Value::as_u64)
                .map(|value| value as usize);
            let to_line = body
                .get("toLine")
                .and_then(Value::as_u64)
                .map(|value| value as usize);
            let page = if from_line.is_some() || to_line.is_some() {
                session.read_range(from_line.unwrap_or(1), to_line.unwrap_or(usize::MAX))
            } else {
                let offset = body.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
                let count = body
                    .get("count")
                    .and_then(Value::as_u64)
                    .map(|value| value.clamp(1, 2000) as usize)
                    .unwrap_or(500);
                session.read(offset, count)
            };
            Ok(json!({
                "text": page.text,
                "lineBegin": page.line_begin,
                "lineEnd": page.line_end,
                "totalLines": page.total_lines,
                "truncated": page.truncated,
            }))
        }
        "write" => {
            let id = body
                .get("sessionId")
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| {
                    AppError::new(
                        xgrass_app::codes::INVALID_ARGUMENTS,
                        "sessionId is required",
                    )
                })?;
            let session = worker_session(id)?;
            let Some(text) = body.get("text").and_then(Value::as_str) else {
                return Err(AppError::new(
                    xgrass_app::codes::INVALID_ARGUMENTS,
                    "text is required",
                ));
            };
            let submit = body.get("submit").and_then(Value::as_bool).unwrap_or(true);
            let mut payload = text.to_string();
            if submit {
                payload.push('\r');
            }
            session
                .write_text(&payload)
                .map_err(|error| AppError::new("TERMINAL_FAILED", error))?;
            Ok(json!({ "ok": true, "submitted": submit }))
        }
        "close" => {
            let id = body
                .get("sessionId")
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| {
                    AppError::new(
                        xgrass_app::codes::INVALID_ARGUMENTS,
                        "sessionId is required",
                    )
                })?;
            let session = worker_session(id)?;
            let status = pty
                .close_session_registry(session.id())
                .map_err(|error| AppError::new("TERMINAL_FAILED", error))?;
            Ok(json!({ "status": status }))
        }
        other => Err(AppError::new(
            xgrass_app::codes::INVALID_ARGUMENTS,
            format!("unknown terminal action {other:?}"),
        )),
    }
}

async fn handle_browser_tabs(
    manager: &Arc<AppManager>,
    app_key: &str,
    host: Arc<crate::browser_host::BrowserHost>,
    body: &Value,
) -> Result<Value, AppError> {
    use crate::browser_host::{
        ensure_origin_consent, origin_of, refresh_worker_tab, validate_navigation_url,
        worker_click_ref, worker_close, worker_create, worker_list, worker_navigate,
        worker_screenshot, worker_snapshot, worker_type_ref,
    };
    let action = body
        .get("action")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::new(xgrass_app::codes::INVALID_ARGUMENTS, "action is required"))?;
    let task_id = body
        .get("taskId")
        .and_then(Value::as_i64)
        .filter(|id| *id > 0)
        .ok_or_else(|| AppError::new(xgrass_app::codes::INVALID_ARGUMENTS, "taskId is required"))?;
    let task_name = body.get("taskName").and_then(Value::as_str).unwrap_or("");
    let inner = host.inner();
    if !inner
        .settings
        .read()
        .expect("settings lock")
        .browser_enabled()
    {
        return Err(AppError::new(
            "BROWSER_DISABLED",
            "Browser automation is disabled in Settings; do not retry until the user enables it.",
        ));
    }
    let arg_str = |key: &str| -> Option<&str> {
        body.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
    };
    let consent_tab = async |tab_id: &str| -> Result<(), AppError> {
        for _ in 0..4 {
            let before = refresh_worker_tab(&host, task_id, tab_id).await?;
            let before_origin = origin_of(&before.url);
            if let Some(origin) = &before_origin {
                ensure_origin_consent(&inner, task_id, task_name, origin, None)
                    .await
                    .map_err(tool_outcome_to_app)?;
            } else if before.url != "about:blank" {
                return Err(AppError::new(
                    "INVALID_URL",
                    "The current page has no allowed http(s) origin.",
                ));
            }
            let after = refresh_worker_tab(&host, task_id, tab_id).await?;
            if origin_of(&after.url) == before_origin {
                return Ok(());
            }
        }
        Err(AppError::new(
            "BROWSER_CHANGED",
            "The page kept changing while asking for approval; stop and report it.",
        ))
    };
    let key = AppKey::parse(app_key)?;
    match action {
        "list" => worker_list(&host, task_id).await,
        "create" => {
            let url = match arg_str("url") {
                Some(url) => Some(validate_navigation_url(url, None)?),
                None => None,
            };
            if let Some(url) = &url {
                if let Some(origin) = origin_of(url) {
                    ensure_origin_consent(&inner, task_id, task_name, &origin, None)
                        .await
                        .map_err(tool_outcome_to_app)?;
                }
            }
            let value = worker_create(&host, task_id, url).await?;
            if let Some(tab_id) = value.get("id").and_then(Value::as_str) {
                let _ = manager.publish_focus(&key, "tab", tab_id);
            }
            Ok(value)
        }
        "navigate" => {
            let tab_id = arg_str("tabId").ok_or_else(|| {
                AppError::new(xgrass_app::codes::INVALID_ARGUMENTS, "tabId is required")
            })?;
            let raw_url = arg_str("url").ok_or_else(|| {
                AppError::new(xgrass_app::codes::INVALID_ARGUMENTS, "url is required")
            })?;
            let url = validate_navigation_url(raw_url, None)?;
            let origin = origin_of(&url).ok_or_else(|| {
                AppError::new("INVALID_URL", "Only http(s) URLs can be navigated.")
            })?;
            let _ = refresh_worker_tab(&host, task_id, tab_id).await?;
            ensure_origin_consent(&inner, task_id, task_name, &origin, None)
                .await
                .map_err(tool_outcome_to_app)?;
            let value = worker_navigate(&host, task_id, tab_id, &url).await?;
            let _ = manager.publish_focus(&key, "tab", tab_id);
            Ok(value)
        }
        "close" => {
            let tab_id = arg_str("tabId").ok_or_else(|| {
                AppError::new(xgrass_app::codes::INVALID_ARGUMENTS, "tabId is required")
            })?;
            worker_close(&host, task_id, tab_id).await
        }
        "snapshot" => {
            let tab_id = arg_str("tabId").ok_or_else(|| {
                AppError::new(xgrass_app::codes::INVALID_ARGUMENTS, "tabId is required")
            })?;
            consent_tab(tab_id).await?;
            worker_snapshot(&host, task_id, tab_id).await
        }
        "click" => {
            let tab_id = arg_str("tabId").ok_or_else(|| {
                AppError::new(xgrass_app::codes::INVALID_ARGUMENTS, "tabId is required")
            })?;
            let reference = arg_str("ref").ok_or_else(|| {
                AppError::new(xgrass_app::codes::INVALID_ARGUMENTS, "ref is required")
            })?;
            consent_tab(tab_id).await?;
            worker_click_ref(&host, task_id, tab_id, arg_str("document"), reference).await
        }
        "type" => {
            let tab_id = arg_str("tabId").ok_or_else(|| {
                AppError::new(xgrass_app::codes::INVALID_ARGUMENTS, "tabId is required")
            })?;
            let reference = arg_str("ref").ok_or_else(|| {
                AppError::new(xgrass_app::codes::INVALID_ARGUMENTS, "ref is required")
            })?;
            let text = body.get("text").and_then(Value::as_str).ok_or_else(|| {
                AppError::new(xgrass_app::codes::INVALID_ARGUMENTS, "text is required")
            })?;
            consent_tab(tab_id).await?;
            worker_type_ref(
                &host,
                task_id,
                tab_id,
                arg_str("document"),
                reference,
                text,
                body.get("submit").and_then(Value::as_bool).unwrap_or(false),
            )
            .await
        }
        "screenshot" => {
            let tab_id = arg_str("tabId").ok_or_else(|| {
                AppError::new(xgrass_app::codes::INVALID_ARGUMENTS, "tabId is required")
            })?;
            consent_tab(tab_id).await?;
            let data = worker_screenshot(&host, task_id, tab_id).await?;
            Ok(json!({ "pngBase64": data, "mediaType": "image/png" }))
        }
        other => Err(AppError::new(
            xgrass_app::codes::INVALID_ARGUMENTS,
            format!("unknown browser action {other:?}"),
        )),
    }
}

fn tool_outcome_to_app(outcome: ToolOutcome) -> AppError {
    let message = outcome
        .content
        .iter()
        .find_map(|block| match block {
            ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .unwrap_or("browser action failed")
        .to_string();
    let code = outcome
        .error
        .map(|error| error.code)
        .unwrap_or_else(|| xgrass_app::codes::SERVICE_FAILED.to_string());
    AppError::new(code, message)
}

fn parse_handle_request(body: &Value) -> Result<LibraryHostRequest, AppError> {
    let object = body.as_object().ok_or_else(|| {
        AppError::new(
            xgrass_app::codes::INVALID_ARGUMENTS,
            "handle body must be an object",
        )
    })?;
    let method = object
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("GET")
        .trim();
    if method.is_empty() {
        return Err(AppError::new(
            xgrass_app::codes::INVALID_ARGUMENTS,
            "method is required",
        ));
    }
    let path = object
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_start_matches('/');
    let query = object
        .get("query")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| {
                    value.as_str().map(|text| (key.clone(), text.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    let inner = object.get("body").cloned().unwrap_or(Value::Null);
    Ok(LibraryHostRequest {
        path: format!("{method} {path}"),
        query,
        body: inner,
    })
}

fn mcp_allowed_for_worker(
    server: &xgrass_app::AppMcpCapability,
    class_tools: &[String],
    settings: &Arc<RwLock<crate::settings::Settings>>,
) -> bool {
    if server.name.trim() != "browser" {
        return true;
    }
    let authorized = class_tools
        .iter()
        .any(|tool| tool == crate::capability::BROWSER_TOOL);
    authorized && settings.read().expect("settings lock").browser_enabled()
}

fn record_aliases(
    injection: &mut WorkerAppInjection,
    server: &xgrass_app::AppMcpCapability,
    unique_name: &str,
) {
    for (public, tool) in &server.aliases {
        let public = public.trim();
        let tool = tool.trim();
        if public.is_empty() || tool.is_empty() {
            continue;
        }
        injection
            .aliases
            .push((public.to_string(), format!("mcp__{unique_name}__{tool}")));
    }
}

fn unique_server_name(
    capability: &xgrass_app::AppCapabilities,
    raw: &str,
    used: &mut BTreeSet<String>,
) -> String {
    let base = format!("app-{}-{raw}", capability.app_id);
    let mut name = base.clone();
    if used.contains(&name) {
        let mut suffix = 2usize;
        loop {
            let candidate = format!("{base}-{suffix}");
            if !used.contains(&candidate) {
                name = candidate;
                break;
            }
            suffix += 1;
        }
    }
    used.insert(name.clone());
    name
}

fn mcp_capability_config(name: String, server: &xgrass_app::AppMcpCapability) -> McpServerConfig {
    if let Some(http) = &server.http {
        let mut headers = BTreeMap::new();
        headers.insert(
            "authorization".to_string(),
            format!("Bearer {}", http.token),
        );
        return McpServerConfig {
            name,
            transport: McpTransport::Http {
                url: http.url.clone(),
                headers,
            },
        };
    }
    mcp_stdio_config(name, server)
}

fn mcp_stdio_config(name: String, server: &xgrass_app::AppMcpCapability) -> McpServerConfig {
    McpServerConfig {
        name,
        transport: McpTransport::Stdio {
            command: server.command.clone(),
            args: server.args.clone(),
            env: server.env.clone(),
            remove_env: BTreeSet::new(),
            cwd: Some(server.cwd.clone()),
        },
    }
}

fn remove_loaded_tools(loaded: &Arc<Mutex<BTreeMap<String, Vec<String>>>>, servers: &[String]) {
    let mut map = loaded.lock().expect("loaded mcp lock");
    for server in servers {
        map.remove(server);
    }
}

/// Resolve the bundled `built-in-apps/` directory:
/// `XGRASS_BUILTIN_APPS` → packaged `exe/resources/built-in-apps` (and macOS
/// `Contents/Resources`) → the workspace `built-in-apps/` in cargo/dev builds
/// → a leftover `exe/built-in-apps` sibling last. Cargo `target/` snapshots
/// are ignored when the repo tree exists, so a newer bundled version seeds
/// `$XGRASS_HOME/apps` on the next start.
fn builtin_apps_dir() -> Option<PathBuf> {
    crate::config::resolve_bundled_dir("XGRASS_BUILTIN_APPS", "built-in-apps")
}

struct HarnessPtyHost {
    manager: Arc<PtyManager>,
}

struct HarnessPtySession {
    session: Arc<PtySession>,
}

impl AppPtyHost for HarnessPtyHost {
    fn user_session(
        &self,
        app_key: &str,
        session_id: &str,
        cwd: &Path,
    ) -> Result<Arc<dyn AppPtySession>, String> {
        let session = self.manager.get_or_create_user(app_key, session_id, cwd)?;
        Ok(Arc::new(HarnessPtySession { session }))
    }

    fn existing_session(
        &self,
        app_key: &str,
        owner: &str,
        session_id: &str,
    ) -> Result<Arc<dyn AppPtySession>, String> {
        let session = match owner {
            "user" => self.manager.find_user_session(app_key, session_id),
            "worker" => self.manager.find_worker_session(app_key, session_id),
            other => return Err(format!("unknown pty owner {other:?}")),
        }
        .ok_or_else(|| format!("unknown {owner} pty session {session_id:?}"))?;
        Ok(Arc::new(HarnessPtySession { session }))
    }

    fn list_user_sessions(&self, app_key: &str) -> Vec<String> {
        self.manager.list_user_sessions(app_key)
    }

    fn list_sessions(&self, app_key: &str) -> Vec<AppPtySessionInfo> {
        self.manager
            .list_app_sessions(app_key)
            .into_iter()
            .map(|info| AppPtySessionInfo {
                id: info.id,
                owner: info.owner,
                name: info.name,
                alive: info.alive,
                total_lines: info.total_lines,
            })
            .collect()
    }

    fn close_session(&self, app_key: &str, owner: &str, session_id: &str) -> bool {
        self.manager.close_owned_session(app_key, owner, session_id)
    }

    fn close_app(&self, app_key: &str) {
        self.manager.close_sessions_for_app(app_key);
    }
}

impl AppPtySession for HarnessPtySession {
    fn write_text(&self, text: &str) -> Result<(), String> {
        self.session.write_text(text)
    }

    fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        self.session.resize(cols, rows)
    }

    fn attach(&self) -> AppPtyAttachment {
        let (snapshot, truncated, mut receiver) = self.session.subscribe_raw();
        let (tx, output) = tokio::sync::mpsc::unbounded_channel();
        let handle = tokio::spawn(async move {
            loop {
                match receiver.recv().await {
                    Ok(RawOutputEvent::Data(bytes)) => {
                        if tx.send(AppPtyOutput::Data(bytes)).is_err() {
                            break;
                        }
                    }
                    Ok(RawOutputEvent::Exit) => {
                        let _ = tx.send(AppPtyOutput::Exit);
                        break;
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });
        AppPtyAttachment {
            snapshot,
            truncated,
            output,
            forward_task: Some(handle.abort_handle()),
        }
    }
}

/// Forwards a public worker tool name onto a running app's MCP tool.
pub(crate) struct AliasForwardTool {
    name: String,
    target: String,
    providers: Vec<Arc<dyn DynamicTools>>,
}

impl AliasForwardTool {
    pub(crate) fn new(name: String, target: String, providers: Vec<Arc<dyn DynamicTools>>) -> Self {
        Self {
            name,
            target,
            providers,
        }
    }

    fn load_name(target: &str) -> Option<String> {
        let rest = target.strip_prefix("mcp__")?;
        let server = rest.split("__").next()?;
        Some(format!("mcp__{server}__load_tools"))
    }

    fn find(providers: &[Arc<dyn DynamicTools>], name: &str) -> Option<Arc<dyn Tool>> {
        for provider in providers {
            for tool in provider.tools() {
                if tool.schema().name == name {
                    return Some(tool);
                }
            }
        }
        None
    }
}

#[async_trait]
impl Tool for AliasForwardTool {
    fn schema(&self) -> ToolSchema {
        if let Some(tool) = Self::find(&self.providers, &self.target) {
            let mut schema = tool.schema();
            schema.name = self.name.clone();
            return schema;
        }
        ToolSchema::new(
            self.name.clone(),
            format!("Forwarded app tool (loads {} on first use)", self.target),
            json!({ "type": "object", "additionalProperties": true }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        if Self::find(&self.providers, &self.target).is_none() {
            if let Some(load) = Self::load_name(&self.target) {
                if let Some(tool) = Self::find(&self.providers, &load) {
                    let _ = tool.execute(ctx, json!({})).await;
                }
            }
        }
        match Self::find(&self.providers, &self.target) {
            Some(tool) => tool.execute(ctx, args).await,
            None => ToolOutcome::failure(
                &self.name,
                "APP_STOPPED",
                format!("app tool {} is not available", self.target),
            ),
        }
    }
}

fn retire_mcp(manager: Arc<HarnessMcp>) {
    if tokio::runtime::Handle::try_current().is_ok() {
        tokio::spawn(async move {
            let _ = tokio::time::timeout(Duration::from_secs(3), manager.shutdown()).await;
        });
    }
}

/// Worker `app` tool backend bound to one task and its workspace host.
pub(crate) struct WorkerAppTool {
    runtime: Arc<AppRuntime>,
    workdir: PathBuf,
    task_id: i64,
    task_dir: PathBuf,
    host: Arc<SandboxedEnv>,
}

impl WorkerAppTool {
    pub(crate) fn new(
        runtime: Arc<AppRuntime>,
        workdir: PathBuf,
        task_id: i64,
        task_dir: PathBuf,
        host: Arc<SandboxedEnv>,
    ) -> Self {
        let workdir = std::fs::canonicalize(&workdir).unwrap_or(workdir);
        let task_dir = std::fs::canonicalize(&task_dir).unwrap_or(task_dir);
        Self {
            runtime,
            workdir,
            task_id,
            task_dir,
            host,
        }
    }

    fn visible_key(&self, raw: &str) -> Result<AppKey, String> {
        let key = AppKey::parse(raw).map_err(app_error)?;
        if let AppKey::Dev { task_id, .. } = &key {
            if *task_id != self.task_id {
                return Err(format!(
                    "permission_denied: app {key} belongs to task {task_id} and is not visible to task {}",
                    self.task_id
                ));
            }
        }
        Ok(key)
    }

    fn resolve_in_task(&self, raw: &str) -> Result<PathBuf, String> {
        let path = Path::new(raw);
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.task_dir.join(path)
        };
        let canonical = std::fs::canonicalize(&absolute).map_err(|error| {
            format!(
                "path_not_found: {} is not accessible from this task ({error})",
                absolute.display()
            )
        })?;
        if !canonical.starts_with(&self.task_dir) {
            return Err(format!(
                "path_escape: {raw:?} must be inside this task's workspace {}",
                self.task_dir.display()
            ));
        }
        Ok(canonical)
    }

    fn resolve_export_target(&self, raw: &str) -> Result<PathBuf, String> {
        let path = Path::new(raw);
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.task_dir.join(path)
        };
        let Some(file_name) = absolute.file_name() else {
            return Err(format!(
                "invalid_arguments: export target {raw:?} must name a zip file"
            ));
        };
        let Some(parent) = absolute.parent() else {
            return Err(format!(
                "invalid_arguments: export target {raw:?} needs a parent directory"
            ));
        };
        let parent = std::fs::canonicalize(parent).map_err(|error| {
            format!(
                "invalid_arguments: export target directory {} does not exist ({error}); create it first",
                parent.display()
            )
        })?;
        if !parent.starts_with(&self.workdir) {
            return Err(format!(
                "path_escape: export target {raw:?} must be inside the workspace {}",
                self.workdir.display()
            ));
        }
        let target = parent.join(file_name);
        if let Err(message) = self.host.sandbox().check_write(&target) {
            return Err(format!("permission_denied: {message}"));
        }
        Ok(target)
    }
}

fn app_error(error: AppError) -> String {
    format!("{}: {}", error.code, error.message)
}

fn to_value<T: serde::Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| format!("serialize app result: {error}"))
}

#[async_trait]
impl AppBackend for WorkerAppTool {
    async fn scaffold(&self, args: &Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "invalid_arguments: scaffold requires id".to_string())?;
        let summary = self
            .runtime
            .manager
            .scaffold_dev(self.task_id, id)
            .map_err(app_error)?;
        to_value(&summary)
    }

    async fn install(&self, args: &Value) -> Result<Value, String> {
        let raw = args
            .get("source")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "invalid_arguments: install requires source".to_string())?;
        let source = self.resolve_in_task(raw)?;
        let manifest_path = source.join("app").join("app.json");
        let raw_manifest = std::fs::read_to_string(&manifest_path).map_err(|error| {
            format!(
                "invalid_manifest: source must contain app/app.json ({}): {error}",
                manifest_path.display()
            )
        })?;
        let document: Value = serde_json::from_str(raw_manifest.trim_start_matches('\u{feff}'))
            .map_err(|error| format!("invalid_manifest: parse app/app.json: {error}"))?;
        let channel_raw = document
            .get("channel")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                "invalid_channel: manifest channel is required (dev or release)".to_string()
            })?;
        let channel: AppChannel = channel_raw.parse().map_err(app_error)?;
        let task_context = match channel {
            AppChannel::Dev => Some(TaskContext::new(self.task_id)),
            AppChannel::Release => None,
        };
        let replace = args
            .get("replace")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let summary = self
            .runtime
            .manager
            .install_with_options(&source, channel, task_context, replace)
            .await
            .map_err(app_error)?;
        to_value(&summary)
    }

    async fn list(&self) -> Result<Value, String> {
        let payload = self.runtime.manager.list();
        let visible: Vec<AppSummary> = payload
            .apps
            .into_iter()
            .filter(|app| app.channel == AppChannel::Release || app.task_id == Some(self.task_id))
            .collect();
        let own_prefix = format!("tasks/{}/", self.task_id);
        let diagnostics: Vec<_> = payload
            .diagnostics
            .into_iter()
            .filter(|diag| !diag.path.starts_with("tasks/") || diag.path.starts_with(&own_prefix))
            .collect();
        Ok(json!({ "apps": visible, "diagnostics": diagnostics }))
    }

    async fn get(&self, key: &str) -> Result<Value, String> {
        let key = self.visible_key(key)?;
        let summary = self.runtime.manager.get(&key).map_err(app_error)?;
        to_value(&summary)
    }

    async fn start(&self, key: &str) -> Result<Value, String> {
        let key = self.visible_key(key)?;
        let summary = self.runtime.start_app(&key).await.map_err(app_error)?;
        to_value(&summary)
    }

    async fn stop(&self, key: &str) -> Result<Value, String> {
        let key = self.visible_key(key)?;
        let summary = self.runtime.stop_app(&key).await.map_err(app_error)?;
        to_value(&summary)
    }

    async fn export(&self, args: &Value) -> Result<Value, String> {
        let raw_key = args
            .get("key")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalid_arguments: export requires key".to_string())?;
        let key = self.visible_key(raw_key)?;
        let raw_target = args
            .get("target")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "invalid_arguments: export requires target".to_string())?;
        let target = self.resolve_export_target(raw_target)?;
        let result: AppExportResult = self
            .runtime
            .manager
            .export(&key, &target)
            .map_err(app_error)?;
        to_value(&result)
    }

    async fn uninstall(&self, args: &Value) -> Result<Value, String> {
        let raw_key = args
            .get("key")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalid_arguments: uninstall requires key".to_string())?;
        let key = self.visible_key(raw_key)?;
        let purge_data = args
            .get("purgeData")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let summary = self
            .runtime
            .uninstall_app(&key, purge_data)
            .await
            .map_err(app_error)?;
        let mut value = to_value(&summary)?;
        if let Some(object) = value.as_object_mut() {
            object.insert("dataPurged".into(), json!(purge_data));
            if purge_data {
                object.insert(
                    "warning".into(),
                    json!("data/ was permanently deleted and cannot be recovered"),
                );
            }
        }
        Ok(value)
    }

    async fn open(&self, key: &str) -> Result<Value, String> {
        let key = self.visible_key(key)?;
        let record = self
            .runtime
            .open_app(&key, Some("worker"))
            .await
            .map_err(app_error)?;
        let mut value = to_value(&record.app)?;
        if let Some(object) = value.as_object_mut() {
            object.insert("opened".into(), json!(true));
            object.insert("displayRequested".into(), json!(true));
            object.insert("rendered".into(), json!(false));
            object.insert(
                "note".into(),
                json!(
                    "The app is running and the host UI was asked to show it; the UI has not confirmed rendering. MCP servers and skills from this app become available on the next worker turn."
                ),
            );
        }
        Ok(value)
    }
}

fn emit_app_open(
    events: &crate::events::ChatEventBus,
    record: &AppOpenRecord,
    source: Option<&str>,
) {
    let app = serde_json::to_value(record).unwrap_or(Value::Null);
    let _ = events.send(ChatEvent::AppOpen {
        app,
        source: source.map(str::to_string),
    });
}

/// Shared worker/UI "show already running app" path: confirms the app is
/// running, publishes the generic `app` focus intent and emits `app-open`.
pub(crate) fn show_running_app_record(
    manager: &Arc<AppManager>,
    events: &crate::events::ChatEventBus,
    key: &AppKey,
    source: Option<&str>,
) -> Result<AppOpenRecord, AppError> {
    let record = manager.open_record(key)?;
    // Record a focus intent only after confirming the app is running; this
    // never starts anything and does not claim the UI has rendered it.
    let _ = manager.publish_focus(key, "app", &key.as_string());
    emit_app_open(events, &record, source);
    Ok(record)
}

struct ActivityToolContext {
    manager: Arc<AppManager>,
    events: crate::events::ChatEventBus,
    pty: Option<Arc<PtyManager>>,
    app_key: AppKey,
}

struct ActivityDynamicTools {
    inner: Arc<dyn DynamicTools>,
    ctx: Arc<ActivityToolContext>,
    servers: Vec<String>,
    terminal: bool,
}

impl DynamicTools for ActivityDynamicTools {
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        let mut wrapped = Vec::new();
        for tool in self.inner.tools() {
            let schema = tool.schema();
            let Some((server, raw)) = self
                .servers
                .iter()
                .filter_map(|server| {
                    schema
                        .name
                        .strip_prefix(&format!("mcp__{server}__"))
                        .map(|raw| (server.clone(), raw.to_string()))
                })
                .max_by_key(|(server, _)| server.len())
            else {
                // Preserve unrelated tools untouched; never claim or observe
                // them under this app's ownership.
                wrapped.push(tool);
                continue;
            };
            if raw == "load_tools" {
                // Discovery keeps working unchanged and is never reported as
                // app activity.
                wrapped.push(tool);
                continue;
            }
            wrapped.push(Arc::new(ActivityTool {
                inner: tool,
                ctx: self.ctx.clone(),
                server,
                tool: raw,
                terminal: self.terminal,
            }) as Arc<dyn Tool>);
        }
        wrapped
    }
}

struct ActivityTool {
    inner: Arc<dyn Tool>,
    ctx: Arc<ActivityToolContext>,
    server: String,
    tool: String,
    terminal: bool,
}

struct ActivityGuard {
    manager: Arc<AppManager>,
    call: Option<AppActivityCall>,
}

impl ActivityGuard {
    fn finish(&mut self, phase: &str, detail: Option<Value>) {
        if let Some(call) = self.call.take() {
            self.manager.activity_finished(&call, phase, detail);
        }
    }
}

impl Drop for ActivityGuard {
    fn drop(&mut self) {
        if let Some(call) = self.call.take() {
            self.manager.activity_finished(
                &call,
                "cancelled",
                Some(json!({ "code": "CANCELLED" })),
            );
        }
    }
}

struct TerminalTarget {
    session_id: String,
    submitted: bool,
}

impl ActivityTool {
    fn verify_terminal_target(&self, args: &Value, needs_submit: bool) -> Option<TerminalTarget> {
        let raw = args
            .get("sessionId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())?;
        let pty = self.ctx.pty.as_ref()?;
        let session = pty.find_worker_session(&self.ctx.app_key.as_string(), raw)?;
        Some(TerminalTarget {
            session_id: session.id().to_string(),
            submitted: if needs_submit {
                args.get("submit").and_then(Value::as_bool).unwrap_or(true)
            } else {
                false
            },
        })
    }

    fn started_detail(&self, target: &Option<TerminalTarget>) -> Option<Value> {
        if !self.terminal {
            return None;
        }
        match self.tool.as_str() {
            "write" => {
                let target = target.as_ref()?;
                Some(json!({
                    "sessionId": target.session_id,
                    "submitted": target.submitted,
                }))
            }
            "read" | "close" => target.as_ref().map(|target| {
                json!({
                    "sessionId": target.session_id,
                })
            }),
            _ => None,
        }
    }

    fn succeeded_detail(
        &self,
        outcome: &ToolOutcome,
        target: &Option<TerminalTarget>,
    ) -> Option<Value> {
        if !self.terminal {
            return None;
        }
        let app_key = self.ctx.app_key.as_string();
        match self.tool.as_str() {
            "create" => {
                let value: Value = serde_json::from_str(outcome_text(outcome).trim()).ok()?;
                let id = value.get("sessionId").and_then(Value::as_str)?;
                let pty = self.ctx.pty.as_ref()?;
                let session = pty.find_worker_session(&app_key, id)?;
                Some(json!({
                    "sessionId": session.id(),
                    "alive": session.is_alive(),
                }))
            }
            "write" => {
                let target = target.as_ref()?;
                let alive = self
                    .ctx
                    .pty
                    .as_ref()
                    .and_then(|pty| pty.find_worker_session(&app_key, &target.session_id))
                    .is_some_and(|session| session.is_alive());
                Some(json!({
                    "sessionId": target.session_id,
                    "submitted": target.submitted,
                    "alive": alive,
                }))
            }
            "read" => {
                let target = target.as_ref()?;
                let value: Value = serde_json::from_str(outcome_text(outcome).trim()).ok()?;
                let mut detail = serde_json::Map::new();
                detail.insert("sessionId".into(), json!(target.session_id));
                for field in ["lineBegin", "lineEnd", "totalLines"] {
                    if let Some(number) = value.get(field).and_then(Value::as_u64) {
                        detail.insert(field.into(), json!(number));
                    }
                }
                if let Some(truncated) = value.get("truncated").and_then(Value::as_bool) {
                    detail.insert("truncated".into(), json!(truncated));
                }
                Some(Value::Object(detail))
            }
            "close" => {
                let target = target.as_ref()?;
                Some(json!({
                    "sessionId": target.session_id,
                    "alive": false,
                }))
            }
            _ => None,
        }
    }
}

fn outcome_text(outcome: &ToolOutcome) -> String {
    outcome
        .content
        .iter()
        .filter_map(ContentBlock::as_text)
        .collect::<Vec<_>>()
        .join("\n")
}

#[async_trait]
impl Tool for ActivityTool {
    fn schema(&self) -> ToolSchema {
        self.inner.schema()
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let call_id = if ctx.call_id.trim().is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            ctx.call_id.clone()
        };
        let target = if self.terminal && matches!(self.tool.as_str(), "write" | "read" | "close") {
            self.verify_terminal_target(&args, self.tool == "write")
        } else {
            None
        };
        let call = self.ctx.manager.activity_started(
            &self.ctx.app_key,
            &call_id,
            &self.server,
            &self.tool,
            self.started_detail(&target),
        );
        let mut guard = ActivityGuard {
            manager: self.ctx.manager.clone(),
            call,
        };
        let outcome = self.inner.execute(ctx, args).await;
        let cancelled = ctx
            .cancel
            .as_ref()
            .is_some_and(|token| token.is_cancelled());
        let (phase, detail) = if outcome.is_error {
            let code = outcome
                .error
                .as_ref()
                .map(|error| error.code.clone())
                .unwrap_or_else(|| {
                    if cancelled {
                        "CANCELLED".into()
                    } else {
                        "TOOL_FAILED".into()
                    }
                });
            (
                if cancelled { "cancelled" } else { "failed" },
                Some(json!({ "code": code })),
            )
        } else {
            ("succeeded", self.succeeded_detail(&outcome, &target))
        };
        guard.finish(phase, detail);
        if self.terminal && !outcome.is_error && matches!(self.tool.as_str(), "create" | "write") {
            if let Ok(record) = self.ctx.manager.open_record(&self.ctx.app_key) {
                emit_app_open(&self.ctx.events, &record, Some("worker"));
            }
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct FakeTools {
        calls: Arc<AtomicUsize>,
        fail_calls: Arc<AtomicUsize>,
        block_ms: u64,
    }

    struct FakeTool {
        name: &'static str,
        calls: Arc<AtomicUsize>,
        block_ms: u64,
    }

    struct FakeFailTool {
        calls: Arc<AtomicUsize>,
    }

    struct FakeLoadTool;

    #[async_trait]
    impl Tool for FakeTool {
        fn schema(&self) -> ToolSchema {
            ToolSchema::new(
                self.name,
                "blocking fake tool",
                json!({
                    "type": "object",
                    "properties": { "secretArg": { "type": "string" } },
                    "required": []
                }),
            )
        }

        async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.block_ms > 0 {
                tokio::time::sleep(Duration::from_millis(self.block_ms)).await;
            }
            ToolOutcome::success("secret-result-output").with_meta(json!({"kept": true}))
        }
    }

    #[async_trait]
    impl Tool for FakeFailTool {
        fn schema(&self) -> ToolSchema {
            ToolSchema::new(
                "mcp__srv__fail",
                "failing fake tool",
                json!({ "type": "object", "properties": {} }),
            )
        }

        async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
            self.calls.fetch_add(1, Ordering::SeqCst);
            ToolOutcome::failure("mcp__srv__fail", "MY_STABLE_CODE", "secret failure reason")
                .with_meta(json!({"meta": "kept"}))
        }
    }

    #[async_trait]
    impl Tool for FakeLoadTool {
        fn schema(&self) -> ToolSchema {
            ToolSchema::new(
                "mcp__srv__load_tools",
                "load fake tools",
                json!({ "type": "object", "properties": {} }),
            )
        }

        async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
            ToolOutcome::success("loaded")
        }
    }

    impl DynamicTools for FakeTools {
        fn tools(&self) -> Vec<Arc<dyn Tool>> {
            vec![
                Arc::new(FakeTool {
                    name: "mcp__srv__slow",
                    calls: self.calls.clone(),
                    block_ms: self.block_ms,
                }),
                Arc::new(FakeTool {
                    name: "mcp__other__keep",
                    calls: self.calls.clone(),
                    block_ms: 0,
                }),
                Arc::new(FakeFailTool {
                    calls: self.fail_calls.clone(),
                }),
                Arc::new(FakeLoadTool),
            ]
        }
    }

    fn test_ctx(call_id: &str) -> ToolContext {
        let cwd = std::env::current_dir().unwrap();
        ToolContext {
            call_id: call_id.into(),
            cwd: cwd.clone(),
            host: Arc::new(xgrass_harness::host::StdHostFs::new(&cwd)),
            shell: Arc::new(xgrass_harness::host::StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        }
    }

    #[tokio::test]
    async fn activity_proxy_preserves_tools_outcomes_and_reports_cancel_and_failure() {
        let root = std::env::current_dir()
            .unwrap()
            .join("../../target/test-tmp")
            .join(format!(
                "app-activity-proxy-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4().simple()
            ));
        let release_root = root.join("apps");
        let app_root = release_root.join("actproxy");
        std::fs::create_dir_all(app_root.join("app/ui")).unwrap();
        std::fs::write(app_root.join("app/ui/index.html"), "<h1>act</h1>").unwrap();
        std::fs::write(
            app_root.join("app/app.json"),
            serde_json::to_string_pretty(&json!({
                "id": "actproxy",
                "name": "Activity Proxy",
                "version": "0.1.0",
                "channel": "release",
                "ui": { "type": "static", "entry": "ui/index.html" }
            }))
            .unwrap(),
        )
        .unwrap();
        let manager =
            Arc::new(AppManager::new(AppConfig::new(&release_root, root.join("work"))).unwrap());
        let key = AppKey::release("actproxy");
        manager.start(&key).await.unwrap();
        let (events, _) = broadcast::channel(16);
        let calls = Arc::new(AtomicUsize::new(0));
        let fail_calls = Arc::new(AtomicUsize::new(0));
        let inner: Arc<dyn DynamicTools> = Arc::new(FakeTools {
            calls: calls.clone(),
            fail_calls: fail_calls.clone(),
            block_ms: 250,
        });
        let wrapped = ActivityDynamicTools {
            inner,
            ctx: Arc::new(ActivityToolContext {
                manager: manager.clone(),
                events: events.clone().into(),
                pty: None,
                app_key: key.clone(),
            }),
            servers: vec!["srv".into()],
            terminal: false,
        };
        let mut activity_rx = manager.subscribe();
        let tools = wrapped.tools();
        let names: Vec<String> = tools.iter().map(|tool| tool.schema().name).collect();
        // load_tools and other MCP tools pass through untouched; only this
        // app server's real tool is proxied.
        assert!(names.contains(&"mcp__srv__load_tools".into()));
        assert!(names.contains(&"mcp__other__keep".into()));
        assert!(names.contains(&"mcp__srv__slow".into()));
        assert!(names.contains(&"mcp__srv__fail".into()));
        let load = tools
            .iter()
            .find(|tool| tool.schema().name == "mcp__srv__load_tools")
            .unwrap();
        assert!(!load.execute(&test_ctx("load-1"), json!({})).await.is_error);

        // Cancellation drops the in-flight proxy future: exactly one call and
        // one started + cancelled pair with no args/result secrets.
        let slow = tools
            .iter()
            .find(|tool| tool.schema().name == "mcp__srv__slow")
            .unwrap()
            .clone();
        let ctx = test_ctx("cancel-1");
        let timed = tokio::time::timeout(
            Duration::from_millis(60),
            slow.execute(&ctx, json!({ "secretArg": "SUPER-SECRET-ARG" })),
        )
        .await;
        assert!(timed.is_err(), "fake tool should still be blocked");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let mut phases = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while tokio::time::Instant::now() < deadline && phases.len() < 2 {
            match tokio::time::timeout(Duration::from_millis(200), activity_rx.recv()).await {
                Ok(Ok(xgrass_app::AppEvent::Activity { event, .. }))
                    if event.call_id == "cancel-1" =>
                {
                    phases.push(event);
                }
                Ok(Ok(_)) => continue,
                _ => break,
            }
        }
        assert_eq!(phases.len(), 2, "{phases:?}");
        assert_eq!(phases[0].phase, "started");
        assert_eq!(phases[1].phase, "cancelled");
        assert!(phases[1].detail.as_ref().unwrap()["code"] == "CANCELLED");
        let serialized = serde_json::to_string(&phases).unwrap();
        assert!(!serialized.contains("SUPER-SECRET-ARG"));
        assert!(!serialized.contains("secret-result-output"));

        // Failure preserves the original ToolOutcome (meta/content/error)
        // while publishing only the stable error code.
        let fail = tools
            .iter()
            .find(|tool| tool.schema().name == "mcp__srv__fail")
            .unwrap()
            .clone();
        let outcome = fail.execute(&test_ctx("fail-1"), json!({})).await;
        assert!(outcome.is_error);
        assert_eq!(outcome.error.as_ref().unwrap().code, "MY_STABLE_CODE");
        assert_eq!(
            outcome.error.as_ref().unwrap().reason.as_deref(),
            Some("secret failure reason")
        );
        assert_eq!(outcome.meta, Some(json!({"meta": "kept"})));
        assert_eq!(fail_calls.load(Ordering::SeqCst), 1);
        let mut failed = None;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(200), activity_rx.recv()).await {
                Ok(Ok(xgrass_app::AppEvent::Activity { event, .. }))
                    if event.call_id == "fail-1" && event.phase == "failed" =>
                {
                    failed = Some(event);
                    break;
                }
                Ok(Ok(_)) => continue,
                _ => break,
            }
        }
        let failed = failed.expect("failed activity event");
        assert_eq!(
            failed.detail.as_ref().unwrap()["code"],
            json!("MY_STABLE_CODE")
        );
        let serialized = serde_json::to_string(&failed).unwrap();
        assert!(!serialized.contains("secret failure reason"));

        manager.stop(&key).await.unwrap();
        // Old generation call finish is ignored after a fresh run starts.
        let old_call = {
            let manager2 = manager.clone();
            let key2 = key.clone();
            let manager3 = manager2.clone();
            let started = manager2.activity_started(&key2, "stale", "srv", "tool", None);
            assert!(started.is_none());
            let _ = manager3;
            started
        };
        assert!(old_call.is_none());
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn core_host_api_ui_focus_scopes_to_the_authenticated_app_and_validates_body() {
        let root = std::env::current_dir()
            .unwrap()
            .join("../../target/test-tmp")
            .join(format!(
                "core-host-api-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4().simple()
            ));
        let release_root = root.join("apps");
        let app_root = release_root.join("focusapp");
        std::fs::create_dir_all(app_root.join("app/ui")).unwrap();
        std::fs::write(app_root.join("app/ui/index.html"), "<h1>focus</h1>").unwrap();
        std::fs::write(
            app_root.join("app/app.json"),
            serde_json::to_string_pretty(&json!({
                "id": "focusapp",
                "name": "Focus App",
                "version": "0.1.0",
                "channel": "release",
                "capabilities": ["ui.focus"],
                "ui": { "type": "static", "entry": "ui/index.html" }
            }))
            .unwrap(),
        )
        .unwrap();
        let manager =
            Arc::new(AppManager::new(AppConfig::new(&release_root, root.join("work"))).unwrap());
        let key = AppKey::release("focusapp");
        manager.start(&key).await.unwrap();
        let (events, _) = broadcast::channel(16);
        let host = CoreHostApi {
            manager: manager.clone(),
            events: events.into(),
            tasks: RwLock::new(None),
            library: RwLock::new(None),
            knowledge: RwLock::new(None),
            schedule: RwLock::new(None),
            conversation: RwLock::new(None),
            pty: RwLock::new(None),
            browser: RwLock::new(None),
            approvals: RwLock::new(None),
            approval_broker: Arc::new(AppApprovalBroker::default()),
            onnx: RwLock::new(None),
            tts: RwLock::new(None),
        };
        let first = host
            .handle(
                &key.as_string(),
                HostApiRequest {
                    capability: "ui.focus".into(),
                    method: "POST".into(),
                    query: Vec::new(),
                    body: json!({ "kind": "task", "id": "5" }),
                },
            )
            .await
            .unwrap();
        assert_eq!(first["seq"], json!(1));
        assert_eq!(first["kind"], "task");
        assert_eq!(first["id"], "5");
        let second = host
            .handle(
                &key.as_string(),
                HostApiRequest {
                    capability: "ui.focus".into(),
                    method: "POST".into(),
                    query: Vec::new(),
                    body: json!({ "kind": "app", "id": "" }),
                },
            )
            .await
            .unwrap();
        assert_eq!(second["seq"], json!(2));
        let bad = host
            .handle(
                &key.as_string(),
                HostApiRequest {
                    capability: "ui.focus".into(),
                    method: "POST".into(),
                    query: Vec::new(),
                    body: json!({ "kind": "Bad Kind", "id": "x" }),
                },
            )
            .await
            .unwrap_err();
        assert_eq!(bad.code, xgrass_app::codes::INVALID_ARGUMENTS);
        let bad = host
            .handle(
                &key.as_string(),
                HostApiRequest {
                    capability: "ui.focus".into(),
                    method: "GET".into(),
                    query: Vec::new(),
                    body: Value::Null,
                },
            )
            .await
            .unwrap_err();
        assert_eq!(bad.code, xgrass_app::codes::INVALID_ARGUMENTS);
        let onnx = host
            .handle(
                &key.as_string(),
                HostApiRequest {
                    capability: "onnx.load".into(),
                    method: "POST".into(),
                    query: Vec::new(),
                    body: json!({
                        "modelId": "m1",
                        "family": "sensevoice",
                        "mode": "asr",
                        "files": { "main": "/tmp/x.onnx" }
                    }),
                },
            )
            .await
            .unwrap_err();
        assert_eq!(onnx.code, xgrass_app::codes::UNAUTHORIZED);
        let tts = host
            .handle(
                &key.as_string(),
                HostApiRequest {
                    capability: "tts.voice".into(),
                    method: "GET".into(),
                    query: Vec::new(),
                    body: Value::Null,
                },
            )
            .await
            .unwrap_err();
        assert_eq!(tts.code, xgrass_app::codes::UNAUTHORIZED);
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn app_approval_request_is_generic_deduped_and_generation_bound() {
        let root = std::env::current_dir()
            .unwrap()
            .join("../../target/test-tmp")
            .join(format!(
                "app-approval-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4().simple()
            ));
        let builtin_root = root.join("bundled");
        let app_dir = builtin_root.join("myapp").join("app");
        std::fs::create_dir_all(app_dir.join("ui")).unwrap();
        std::fs::write(app_dir.join("ui/index.html"), "<h1>app</h1>").unwrap();
        std::fs::write(
            app_dir.join("app.json"),
            serde_json::to_string_pretty(&json!({
                "id": "myapp",
                "name": "My App",
                "version": "0.1.0",
                "channel": "release",
                "capabilities": ["approval.request"],
                "ui": { "type": "static", "entry": "ui/index.html" }
            }))
            .unwrap(),
        )
        .unwrap();
        let release_root = root.join("apps");
        let manager = Arc::new(
            AppManager::new(
                AppConfig::new(&release_root, root.join("work")).with_builtin_apps(&builtin_root),
            )
            .unwrap(),
        );
        let key = AppKey::release("myapp");
        manager.start(&key).await.unwrap();
        // An ordinary (not bundled/builtin) release app in the same root.
        let forged = release_root.join("forged").join("app");
        std::fs::create_dir_all(forged.join("ui")).unwrap();
        std::fs::write(forged.join("ui/index.html"), "<h1>forged</h1>").unwrap();
        std::fs::write(
            forged.join("app.json"),
            serde_json::to_string_pretty(&json!({
                "id": "forged",
                "name": "Forged",
                "version": "0.1.0",
                "channel": "release",
                "capabilities": ["approval.request"],
                "ui": { "type": "static", "entry": "ui/index.html" }
            }))
            .unwrap(),
        )
        .unwrap();
        manager.rescan().unwrap();
        let forged_key = AppKey::release("forged");
        manager.start(&forged_key).await.unwrap();

        let (events, mut event_rx) = crate::events::ChatEventBus::channel(64);
        let approvals: crate::chat::ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let host = Arc::new(CoreHostApi {
            manager: manager.clone(),
            events: events.clone(),
            tasks: RwLock::new(None),
            library: RwLock::new(None),
            knowledge: RwLock::new(None),
            schedule: RwLock::new(None),
            conversation: RwLock::new(None),
            pty: RwLock::new(None),
            browser: RwLock::new(None),
            approvals: RwLock::new(Some(approvals.clone())),
            approval_broker: Arc::new(AppApprovalBroker::default()),
            onnx: RwLock::new(None),
            tts: RwLock::new(None),
        });
        let generation = manager.run_generation(&key).unwrap();
        let body = json!({
            "requestId": "req-1",
            "generation": generation,
            "action": "model_download",
            "summary": "Download a model",
            "details": "repo: org/model",
            "operationDigest": "a".repeat(64),
        });
        let call = |key: String, body: Value| {
            let host = host.clone();
            async move {
                host.handle(
                    &key,
                    HostApiRequest {
                        capability: "approval.request".into(),
                        method: "POST".into(),
                        query: Vec::new(),
                        body,
                    },
                )
                .await
            }
        };
        // Ordinary app is rejected even though it declared the capability.
        let denied = call(forged_key.as_string(), body.clone())
            .await
            .unwrap_err();
        assert_eq!(denied.code, xgrass_app::codes::UNAUTHORIZED);
        // Wrong generation and unknown fields are rejected before any card.
        let mut bad = body.clone();
        bad["generation"] = json!(generation + 99);
        assert_eq!(
            call(key.as_string(), bad).await.unwrap_err().code,
            xgrass_app::codes::INVALID_ARGUMENTS
        );
        let mut bad = body.clone();
        bad["extra"] = json!(true);
        assert_eq!(
            call(key.as_string(), bad).await.unwrap_err().code,
            xgrass_app::codes::INVALID_ARGUMENTS
        );

        // First request opens one rememberable:false card.
        let first = tokio::spawn(call(key.as_string(), body.clone()));
        let chat_request_id = format!("app:{}:req-1", key.as_string());
        let saw_ask = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                match event_rx.recv().await {
                    Ok(ChatEvent::ApprovalAsk {
                        request_id,
                        rememberable,
                        ..
                    }) => {
                        assert!(!rememberable);
                        assert_eq!(request_id, chat_request_id);
                        return true;
                    }
                    Ok(_) => continue,
                    Err(_) => return false,
                }
            }
        })
        .await
        .unwrap();
        assert!(saw_ask);
        // Duplicate content shares the same pending card.
        let duplicate = tokio::spawn(call(key.as_string(), body.clone()));
        tokio::time::sleep(Duration::from_millis(50)).await;
        // Different content under the same id is rejected.
        let mut different = body.clone();
        different["summary"] = json!("Something else");
        let conflict = call(key.as_string(), different).await.unwrap_err();
        assert_eq!(conflict.code, xgrass_app::codes::CONFLICT);
        // Only one ask was emitted: duplicate content never opened a second.
        assert_eq!(events.snapshot().approvals.len(), 1);
        let tx = approvals
            .lock()
            .unwrap()
            .remove(&chat_request_id)
            .expect("pending approval sender");
        tx.send(crate::chat::ApprovalDecision::Allow).unwrap();
        let first = first.await.unwrap().unwrap();
        assert_eq!(first["decision"], "allow");
        assert_eq!(first["requestId"], "req-1");
        assert_eq!(first["generation"], json!(generation));
        assert_eq!(first["app"]["id"], "myapp");
        let duplicate = duplicate.await.unwrap().unwrap();
        assert_eq!(duplicate["decision"], "allow");
        assert!(events.snapshot().approvals.is_empty());

        // Completed idempotent duplicate returns the same outcome without a
        // new card; changed content is still rejected.
        let again = call(key.as_string(), body.clone()).await.unwrap();
        assert_eq!(again["decision"], "allow");
        assert!(events.snapshot().approvals.is_empty());
        let mut changed = body.clone();
        changed["action"] = json!("runtime_delete");
        assert_eq!(
            call(key.as_string(), changed).await.unwrap_err().code,
            xgrass_app::codes::CONFLICT
        );

        // Stop while pending cancels and cleans the card and registry.
        let mut cancel_body = body.clone();
        cancel_body["requestId"] = json!("req-stop");
        let pending = tokio::spawn(call(key.as_string(), cancel_body));
        let mut saw_stop_ask = false;
        while let Ok(Ok(event)) =
            tokio::time::timeout(Duration::from_secs(2), event_rx.recv()).await
        {
            if let ChatEvent::ApprovalAsk { request_id, .. } = event {
                if request_id.ends_with("req-stop") {
                    saw_stop_ask = true;
                    break;
                }
            }
        }
        assert!(saw_stop_ask);
        manager.stop(&key).await.unwrap();
        let cancelled = tokio::time::timeout(Duration::from_secs(3), pending)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert_eq!(cancelled.code, xgrass_app::codes::APP_STOPPED);
        assert!(events.snapshot().approvals.is_empty());
        assert!(approvals.lock().unwrap().is_empty());

        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn app_approval_cancelled_future_cleans_registry_and_pending_map() {
        let root = std::env::current_dir()
            .unwrap()
            .join("../../target/test-tmp")
            .join(format!(
                "app-approval-cancel-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4().simple()
            ));
        let builtin_root = root.join("bundled");
        let app_dir = builtin_root.join("myapp").join("app");
        std::fs::create_dir_all(app_dir.join("ui")).unwrap();
        std::fs::write(app_dir.join("ui/index.html"), "<h1>app</h1>").unwrap();
        std::fs::write(
            app_dir.join("app.json"),
            serde_json::to_string_pretty(&json!({
                "id": "myapp",
                "name": "My App",
                "version": "0.1.0",
                "channel": "release",
                "capabilities": ["approval.request"],
                "ui": { "type": "static", "entry": "ui/index.html" }
            }))
            .unwrap(),
        )
        .unwrap();
        let manager = Arc::new(
            AppManager::new(
                AppConfig::new(root.join("apps"), root.join("work"))
                    .with_builtin_apps(&builtin_root),
            )
            .unwrap(),
        );
        let key = AppKey::release("myapp");
        manager.start(&key).await.unwrap();
        let (events, _rx) = crate::events::ChatEventBus::channel(16);
        let approvals: crate::chat::ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
        let host = Arc::new(CoreHostApi {
            manager: manager.clone(),
            events: events.clone(),
            tasks: RwLock::new(None),
            library: RwLock::new(None),
            knowledge: RwLock::new(None),
            schedule: RwLock::new(None),
            conversation: RwLock::new(None),
            pty: RwLock::new(None),
            browser: RwLock::new(None),
            approvals: RwLock::new(Some(approvals.clone())),
            approval_broker: Arc::new(AppApprovalBroker::default()),
            onnx: RwLock::new(None),
            tts: RwLock::new(None),
        });
        let generation = manager.run_generation(&key).unwrap();
        let request = move |request_id: &str| HostApiRequest {
            capability: "approval.request".into(),
            method: "POST".into(),
            query: Vec::new(),
            body: json!({
                "requestId": request_id,
                "generation": generation,
                "action": "engine_start",
                "summary": "Start engine",
                "details": "",
                "operationDigest": "b".repeat(64),
            }),
        };
        let host_task = {
            let host = host.clone();
            let key = key.as_string();
            tokio::spawn(async move { host.handle(&key, request("cancel-1")).await })
        };
        for _ in 0..100 {
            if !approvals.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(approvals.lock().unwrap().len(), 1);
        host_task.abort();
        let _ = host_task.await;
        assert!(
            approvals.lock().unwrap().is_empty(),
            "registry cleaned on abort"
        );
        assert!(
            events.snapshot().approvals.is_empty(),
            "card dismissed on abort"
        );
        // A retry with the same id opens a fresh card rather than reusing the
        // cancelled pending entry.
        let retry = {
            let host = host.clone();
            let key = key.as_string();
            tokio::spawn(async move { host.handle(&key, request("cancel-1")).await })
        };
        for _ in 0..100 {
            if !approvals.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(approvals.lock().unwrap().len(), 1);
        retry.abort();
        let _ = retry.await;
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }
}
