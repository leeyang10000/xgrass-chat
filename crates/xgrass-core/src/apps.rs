//! Core integration for the standalone `xgrass-app` platform: shared manager,
//! app MCP handle registry, worker capability injection and the worker tool
//! backend. Core (not `xgrass-app`) owns harness MCP managers and worker
//! scheduling.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::broadcast;

use xgrass_app::{
    AppChannel, AppConfig, AppError, AppExportResult, AppKey, AppListPayload, AppManager,
    AppStatus, AppSummary, TaskContext,
};
use xgrass_harness::mcp::{
    McpEvent, McpEventSink, McpManager as HarnessMcp, McpServerConfig, McpTransport,
};
use xgrass_harness::skills::Skill;
use xgrass_harness::tool::DynamicTools;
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
}

impl WorkerAppInjection {
    pub(crate) fn empty() -> Self {
        Self {
            skills: Vec::new(),
            providers: Vec::new(),
            allowed_mcp: Vec::new(),
        }
    }
}

/// Shared app platform runtime owned by `ChatService`, rebuilt runtime keeps
/// using the same manager and MCP registry.
pub(crate) struct AppRuntime {
    pub(crate) manager: Arc<AppManager>,
    mcp: Mutex<HashMap<AppKey, AppMcpEntry>>,
    events: broadcast::Sender<ChatEvent>,
}

impl AppRuntime {
    pub(crate) async fn new(
        config: &Config,
        events: broadcast::Sender<ChatEvent>,
    ) -> Result<Arc<Self>, String> {
        let release_root = config.app_release_root()?;
        let layout = RuntimeLayout::for_data_dir(&config.data_dir);
        let python = layout.python().is_file().then(|| layout.python());
        let node = find_executable(&layout.node_dir, "node");
        let git = find_executable(&layout.git_dir, "git");
        let manager = AppManager::start_with_gateway(
            AppConfig::new(release_root, config.workdir.clone())
                .with_interpreters(python, node)
                .with_git(git),
        )
        .await
        .map_err(|error| format!("start app manager: {error}"))?;
        Ok(Arc::new(Self {
            manager,
            mcp: Mutex::new(HashMap::new()),
            events,
        }))
    }

    pub(crate) fn list(&self) -> AppListPayload {
        self.manager.list()
    }

    /// Build the next worker turn's app skills/MCP providers. Existing MCP
    /// handles for a running app are reused across turns; stopped apps are
    /// revoked by the state listener and are absent from the capability
    /// snapshot, so the next turn stops seeing them.
    pub(crate) fn worker_injection(
        &self,
        task_id: i64,
        class_mcp: &[String],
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
        let mut used: BTreeSet<String> = class_mcp.iter().cloned().collect();
        let mut registry = self.mcp.lock().expect("app mcp lock");
        for capability in &capabilities {
            if capability.mcp.is_empty() {
                continue;
            }
            // Reuse a cached manager unless its server names collide with this
            // turn's class/app servers (for example after a class edit).
            if let Some(entry) = registry.get(&capability.key) {
                if entry.servers.iter().all(|name| !used.contains(name)) {
                    for name in &entry.servers {
                        used.insert(name.clone());
                    }
                    injection
                        .providers
                        .push(entry.manager.dynamic_provider_for(entry.servers.clone()));
                    injection.allowed_mcp.extend(entry.servers.iter().cloned());
                    continue;
                }
                if let Some(old) = registry.remove(&capability.key) {
                    retire_mcp(old.manager);
                }
            }
            let mut servers = Vec::new();
            let mut configs = Vec::new();
            for server in &capability.mcp {
                let base = format!("app-{}-{}", capability.app_id, server.name);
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
                servers.push(name.clone());
                configs.push(McpServerConfig {
                    name,
                    transport: McpTransport::Stdio {
                        command: server.command.clone(),
                        args: server.args.clone(),
                        env: server.env.clone(),
                        remove_env: BTreeSet::new(),
                        cwd: Some(server.cwd.clone()),
                    },
                });
            }
            let events = self.events.clone();
            let sink: McpEventSink = Arc::new(move |event: McpEvent| match event {
                McpEvent::ToolsLoaded { server, tools } => {
                    let _ = events.send(ChatEvent::McpToolsLoaded { server, tools });
                }
                McpEvent::Failed { server, message } => {
                    let _ = events.send(ChatEvent::Error {
                        message: format!("MCP {server}: {message}"),
                        log_path: None,
                    });
                }
            });
            let manager = Arc::new(HarnessMcp::new(configs, sink));
            let provider = manager.dynamic_provider_for(servers.clone());
            registry.insert(
                capability.key.clone(),
                AppMcpEntry {
                    manager,
                    servers: servers.clone(),
                },
            );
            injection.providers.push(provider);
            injection.allowed_mcp.extend(servers);
        }
        injection
    }

    /// Revoke one app's MCP availability and close its handles. Called before
    /// stopping an app and whenever the manager reports it stopped/removed.
    pub(crate) async fn revoke_mcp(&self, key: &AppKey) {
        let entry = {
            let mut registry = self.mcp.lock().expect("app mcp lock");
            registry.remove(key)
        };
        if let Some(entry) = entry {
            let _ = tokio::time::timeout(Duration::from_secs(3), entry.manager.shutdown()).await;
        }
    }

    pub(crate) async fn clear_mcp(&self) {
        let entries: Vec<AppMcpEntry> = {
            let mut registry = self.mcp.lock().expect("app mcp lock");
            registry.drain().map(|(_, entry)| entry).collect()
        };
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
            retire_mcp(entry.manager);
        }
    }

    pub(crate) fn spawn_revoke_mcp(self: &Arc<Self>, key: AppKey) {
        let runtime = self.clone();
        tokio::spawn(async move {
            runtime.revoke_mcp(&key).await;
        });
    }

    pub(crate) async fn stop_app(&self, key: &AppKey) -> Result<AppSummary, AppError> {
        self.revoke_mcp(key).await;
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
        if summary.status == AppStatus::Running {
            return Ok(summary);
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
}
