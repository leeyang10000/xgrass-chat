//! The one conversation: agent construction, event translation, transcript
//! persistence, and the RRULE scheduler.

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use chrono::Utc;
use rpi_agent::events::AgentEvent;
use rpi_agent::{async_stream_fn, Agent, AgentBuilder, AgentMessage, AgentTool};
use rpi_ai::model::{
    Model, OpenaiCompletionsCompat, OpenaiThinkingFormat, StreamingProtocolCompat,
};
use rpi_ai::providers::openai_completions::OpenAiCompletionsProvider;
use rpi_ai::types::{
    Api, Content, ImageContent, ImageContentType, ThinkingLevel, UserContent, UserMessage,
};
use rpi_ai::Provider;
use rpi_harness::skills::format_skills_for_system_prompt;
use rpi_harness::types::Skill;
use rpi_tools::{
    create_bash_tool, create_edit_tool, create_powershell_tool, create_read_tool,
    create_write_tool, ExecutionEnv, ExecutionToolContext, MutatingEnv, OsExecutionEnv,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use tracing::{error, warn};
use xgrass_sandbox::Sandbox;

use crate::config::Config;
use crate::db::Db;
use crate::events::ChatEvent;
use crate::history;
use crate::mcp::McpManager;
use crate::rrule;
use crate::sandbox_env::SandboxedEnv;
use crate::schedule::ScheduleStore;
use crate::settings::{
    env_value, Provider as SettingsProvider, ProviderInput, ProviderModel, Settings,
};
use crate::store;
use crate::tools::{
    EventSender, McpCallTool, McpListTool, McpResourceTool, ScheduleCreateTool, ScheduleEditTool,
    ScheduleListTool, ScheduleViewTool,
};

/// A file the user selected in the composer. Bytes travel as base64 so the
/// same payload works over Axum JSON and Tauri IPC.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentInput {
    pub name: String,
    pub data: String,
}

pub struct ChatService {
    inner: Arc<Inner>,
}

/// Everything that is replaced when the user saves new settings.
struct Runtime {
    config: Config,
    agent: Agent,
    skills: Vec<Skill>,
    mcp: McpManager,
}

struct Inner {
    runtime: RwLock<Runtime>,
    /// The process environment, kept so every rebuild starts from it. A saved
    /// provider overrides it; deleting one falls back here instead of keeping
    /// the route that was just removed.
    environment: Config,
    /// Persisted file contents, kept so a partial save can preserve the API
    /// key the user did not retype.
    settings: RwLock<Settings>,
    db: Db,
    events: broadcast::Sender<ChatEvent>,
    schedules: ScheduleStore,
    busy: AtomicBool,
    started: AtomicBool,
    pump: Mutex<Option<CancellationToken>>,
}

impl Clone for ChatService {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl ChatService {
    pub async fn new(mut config: Config) -> Result<Self, String> {
        config
            .ensure_dirs()
            .map_err(|e| format!("create data dir: {e}"))?;

        let db = Db::open(&config.db_path()).map_err(|e| format!("open database: {e}"))?;
        db.migrate_legacy(&config.data_dir)?;

        // Saved settings win over the environment. A broken file falls back
        // to the environment so the app still starts.
        let mut settings = match Settings::load(&db) {
            Ok(settings) => settings,
            Err(error) => {
                warn!("settings: {error}; using environment values");
                Settings::default()
            }
        };
        // A legacy build may have persisted a protected built-in DeepSeek row,
        // which migration demotes to a deletable catalog entry. An empty
        // provider list stays empty until the user adds a route.
        let environment = config.clone();
        if settings.migrate_providers() {
            if let Err(error) = Settings::save(&db, &settings) {
                warn!("settings: persist provider migration: {error}");
            }
        }
        // A saved workspace that has since been deleted should not stop the
        // app from starting; drop it and keep the rest of the settings.
        if let Err(error) = settings.apply_to(&mut config) {
            warn!("settings: {error}; using environment workspace");
            settings.workdir = None;
            config = environment.clone();
            if let Err(error) = settings.apply_to(&mut config) {
                warn!("settings: {error}; using environment values");
                config = environment.clone();
            }
        }

        let schedules = ScheduleStore::load(&db).map_err(|e| format!("load schedules: {e}"))?;
        let messages = store::load_messages(&db);
        let (events, _) = broadcast::channel::<ChatEvent>(1024);
        let runtime = build_runtime(config, &schedules, events.clone(), messages).await?;

        Ok(Self {
            inner: Arc::new(Inner {
                runtime: RwLock::new(runtime),
                environment,
                settings: RwLock::new(settings),
                db,
                events,
                schedules,
                busy: AtomicBool::new(false),
                started: AtomicBool::new(false),
                pump: Mutex::new(None),
            }),
        })
    }

    /// Start the event pump and the recurrence scheduler once.
    pub fn start(&self) {
        if self
            .inner
            .started
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        self.start_event_pump();
        self.start_scheduler();
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ChatEvent> {
        self.inner.events.subscribe()
    }

    pub fn events_sender(&self) -> broadcast::Sender<ChatEvent> {
        self.inner.events.clone()
    }

    pub fn meta(&self) -> Value {
        let runtime = self.inner.runtime.read().expect("runtime lock");
        json!({
            "provider": runtime.config.provider,
            "model": runtime.config.model,
            "workdir": runtime.config.workdir,
            "thinking": runtime.config.thinking_name(),
            "permission": runtime.config.permission.as_str(),
            "schedules": self.inner.schedules.list().len(),
            "skills": runtime
                .skills
                .iter()
                .map(|skill| json!({
                    "name": skill.name,
                    "description": skill.description,
                }))
                .collect::<Vec<_>>(),
            "mcp": runtime.mcp.meta(),
        })
    }

    /// The editable view of the current settings. The API key is reduced to a
    /// boolean so plaintext never leaves the process.
    pub fn settings(&self) -> Value {
        let runtime = self.inner.runtime.read().expect("runtime lock");
        let stored = self.inner.settings.read().expect("settings lock");
        json!({
            "provider": runtime.config.provider,
            "model": runtime.config.model,
            "baseUrl": runtime.config.base_url,
            "workdir": runtime.config.workdir,
            "thinking": runtime.config.thinking_name(),
            "permission": runtime.config.permission.as_str(),
            "theme": stored.theme,
            "palette": stored.palette,
            "hasApiKey": runtime
                .config
                .api_key
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty()),
        })
    }

    /// Persist the light/dark preference and palette without rebuilding the
    /// agent. Appearance can change while a run is in flight.
    pub fn save_appearance(
        &self,
        theme: Option<String>,
        palette: Option<String>,
    ) -> Result<Value, String> {
        let mut settings = self.inner.settings.read().expect("settings lock").clone();
        settings.merge(Settings {
            theme,
            palette,
            ..Settings::default()
        });
        Settings::save(&self.inner.db, &settings)?;
        *self.inner.settings.write().expect("settings lock") = settings.clone();
        Ok(json!({
            "theme": settings.theme,
            "palette": settings.palette,
        }))
    }

    /// Persist a patch (workspace/thinking and legacy fields), then rebuild
    /// the provider, model, tools and prompt so a changed model, key, base URL
    /// or workspace takes effect immediately.
    pub async fn apply_settings(&self, patch: Settings) -> Result<Value, String> {
        let mut settings = self.inner.settings.read().expect("settings lock").clone();
        settings.merge(patch);
        self.rebuild_with(settings).await?;
        Ok(self.settings())
    }

    /// Provider rows without their keys, plus the active selection.
    pub fn providers(&self) -> Value {
        let settings = self.inner.settings.read().expect("settings lock");
        json!({
            "providers": settings.provider_views(),
            "activeProvider": settings.active_provider,
            "activeModel": settings.active_model,
        })
    }

    /// Which of `names` are set to a non-empty value in this process's
    /// environment. Only booleans leave the process, never the values.
    pub fn env_status(&self, names: Vec<String>) -> Value {
        let mut status = serde_json::Map::new();
        for name in names {
            let name = name.trim();
            if name.is_empty() {
                continue;
            }
            let present = std::env::var(name)
                .ok()
                .is_some_and(|value| !value.trim().is_empty());
            status.insert(name.to_string(), Value::Bool(present));
        }
        Value::Object(status)
    }

    /// Ask an OpenAI-compatible endpoint for its model list. The typed key
    /// wins; otherwise the stored key (or environment fallback) of
    /// `provider_id` is used when the form did not send one.
    pub async fn list_remote_models(
        &self,
        base_url: &str,
        api_key: Option<String>,
        provider_id: Option<String>,
    ) -> Result<Value, String> {
        let base_url = base_url.trim();
        if base_url.is_empty() {
            return Err("请先填写 API 地址，再获取。".into());
        }
        if !base_url.starts_with("http://") && !base_url.starts_with("https://") {
            return Err("API 地址需要以 http:// 或 https:// 开头".into());
        }

        let mut key = api_key
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        if key.is_none() {
            if let Some(id) = provider_id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty())
            {
                let settings = self.inner.settings.read().expect("settings lock");
                if let Some(provider) = settings.provider(id) {
                    key = provider
                        .api_key
                        .as_deref()
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_string)
                        .or_else(|| env_value(&provider.env));
                }
            }
        }

        let url = format!("{}/models", base_url.trim_end_matches('/'));
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| format!("创建 HTTP 客户端失败：{e}"))?;
        let mut request = client.get(&url).header("accept", "application/json");
        if let Some(key) = key {
            request = request.bearer_auth(key);
        }
        let response = request
            .send()
            .await
            .map_err(|e| format!("获取模型失败：{e}"))?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|e| format!("读取模型列表失败：{e}"))?;
        if !status.is_success() {
            let snippet = truncate_body(&body, 300);
            return Err(format!("获取模型失败：HTTP {status}{snippet}"));
        }
        let value: Value =
            serde_json::from_str(&body).map_err(|e| format!("解析模型列表失败：{e}"))?;
        let raw = value
            .get("data")
            .and_then(Value::as_array)
            .or_else(|| value.get("models").and_then(Value::as_array))
            .ok_or_else(|| "响应中没有模型列表".to_string())?;

        let mut seen = HashSet::new();
        let models: Vec<ProviderModel> = raw
            .iter()
            .filter_map(|entry| match entry {
                Value::String(id) => Some((id.clone(), id.clone())),
                Value::Object(object) => {
                    let id = object
                        .get("id")
                        .or_else(|| object.get("name"))
                        .and_then(Value::as_str)?
                        .trim()
                        .to_string();
                    let name = object
                        .get("display_name")
                        .or_else(|| object.get("name"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|name| !name.is_empty())
                        .unwrap_or(&id)
                        .to_string();
                    Some((id, name))
                }
                _ => None,
            })
            .filter(|(id, _)| !id.is_empty() && seen.insert(id.clone()))
            .map(|(id, name)| ProviderModel { id, name })
            .collect();
        Ok(json!({ "models": models }))
    }

    /// Create or update one provider. A saved provider with models becomes the
    /// active one, then the agent is rebuilt so the change is live.
    pub async fn save_provider(&self, input: ProviderInput) -> Result<Value, String> {
        let id = normalize_provider_id(&input.id)?;
        let display_name = input.display_name.trim();
        if display_name.is_empty() {
            return Err("显示名不能为空".into());
        }
        let base_url = input.base_url.trim();
        let models = normalize_models(input.models);

        let mut settings = self.inner.settings.read().expect("settings lock").clone();
        let position = settings.providers.iter().position(|row| row.id == id);
        // No route is built in: DeepSeek is an ordinary catalog entry, so a
        // new or saved row is never flagged as protected.
        let builtin = false;
        let existing_key = position.and_then(|index| settings.providers[index].api_key.clone());
        let api_key = input
            .api_key
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .or(existing_key);
        let source = position
            .map(|index| settings.providers[index].source.clone())
            .filter(|source| source != "builtin")
            .unwrap_or_else(|| normalize_source(input.source.as_deref()).to_string());
        // A catalog route may be configured entirely through the provider's
        // environment; a custom route has no default endpoint of its own.
        if base_url.is_empty() && source == "custom" {
            return Err("自定义模型 API 需要填写 API 地址".into());
        }
        if !base_url.is_empty()
            && !base_url.starts_with("http://")
            && !base_url.starts_with("https://")
        {
            return Err("API 地址需要以 http:// 或 https:// 开头".into());
        }
        let provider = SettingsProvider {
            id: id.clone(),
            display_name: display_name.to_string(),
            base_url: base_url.to_string(),
            api_key,
            models: models.clone(),
            builtin,
            source,
            env: normalize_names(input.env),
            base_url_env: normalize_names(input.base_url_env),
            retry_mode: normalize_retry_mode(input.retry_mode.as_deref()),
        };

        // Switching models only changes the active provider when this row is
        // saved; a selected model outside the catalog survives the edit.
        let keep_model = (settings.active_provider.as_deref() == Some(id.as_str()))
            .then(|| settings.active_model.clone())
            .flatten()
            .filter(|model| !model.trim().is_empty());
        settings.active_provider = Some(id.clone());
        settings.active_model = keep_model.or_else(|| models.first().map(|entry| entry.id.clone()));
        match position {
            Some(index) => settings.providers[index] = provider,
            None => settings.providers.push(provider),
        }

        self.rebuild_with(settings).await?;
        Ok(self.providers())
    }

    /// Remove a provider. Every row is deletable, including a migrated
    /// DeepSeek entry; removing the active provider falls back to the first
    /// remaining row, and removing the last one clears the selection.
    pub async fn delete_provider(&self, id: &str) -> Result<Value, String> {
        let id = id.trim();
        let mut settings = self.inner.settings.read().expect("settings lock").clone();
        let position = settings
            .providers
            .iter()
            .position(|row| row.id == id)
            .ok_or_else(|| format!("提供商 {id} 不存在"))?;
        settings.providers.remove(position);
        if settings.active_provider.as_deref() == Some(id) {
            let next = settings.providers.first().map(|provider| {
                (
                    provider.id.clone(),
                    provider.models.first().map(|model| model.id.clone()),
                )
            });
            settings.active_provider = next.as_ref().map(|(provider, _)| provider.clone());
            settings.active_model = next.and_then(|(_, model)| model);
        }

        self.rebuild_with(settings).await?;
        Ok(self.providers())
    }

    /// Switch the conversation to one provider's model immediately.
    pub async fn select_model(&self, provider: &str, model: &str) -> Result<Value, String> {
        let provider = provider.trim();
        let model = model.trim();
        if provider.is_empty() || model.is_empty() {
            return Err("提供商和模型不能为空".into());
        }
        let mut settings = self.inner.settings.read().expect("settings lock").clone();
        settings
            .provider(provider)
            .ok_or_else(|| format!("提供商 {provider} 不存在"))?;
        // The catalog only decides what the picker lists; an unlisted id is
        // still a valid target.
        settings.active_provider = Some(provider.to_string());
        settings.active_model = Some(model.to_string());

        self.rebuild_with(settings).await?;
        Ok(self.providers())
    }

    /// Stop the current agent, build a new runtime from `settings`, then
    /// persist and install both. A failed build leaves the old runtime alone.
    async fn rebuild_with(&self, settings: Settings) -> Result<(), String> {
        let mut config = self.inner.environment.clone();
        settings.apply_to(&mut config)?;

        // A run in flight holds the old agent; stop it and wait for it to
        // settle before swapping in the rebuilt one.
        let current = self.agent();
        current.abort();
        current.wait_for_idle().await;
        self.inner.busy.store(false, Ordering::SeqCst);

        let messages = current.state().messages;
        let runtime = build_runtime(
            config,
            &self.inner.schedules,
            self.inner.events.clone(),
            messages,
        )
        .await?;

        Settings::save(&self.inner.db, &settings)
            .map_err(|error| format!("save settings: {error}"))?;

        *self.inner.runtime.write().expect("runtime lock") = runtime;
        *self.inner.settings.write().expect("settings lock") = settings;
        self.start_event_pump();
        Ok(())
    }

    pub fn history(&self) -> Value {
        let agent = self.agent();
        history::build(&agent.state().messages, &self.inner.schedules.list())
    }

    pub fn schedules(&self) -> Vec<crate::schedule::ScheduleRecord> {
        self.inner.schedules.list()
    }

    pub fn is_busy(&self) -> bool {
        self.inner.busy.load(Ordering::SeqCst)
    }

    pub fn send_user_text(&self, text: impl Into<String>) -> Result<(), String> {
        self.send_user_message(text, Vec::new())
    }

    /// Send a user turn with optional files. Each file is copied into
    /// `agents/main/uploads/`; the model receives the workspace path (and image
    /// bytes as content blocks).
    pub fn send_user_message(
        &self,
        text: impl Into<String>,
        attachments: Vec<AttachmentInput>,
    ) -> Result<(), String> {
        let text = text.into();
        if text.trim().is_empty() && attachments.is_empty() {
            return Err("message is empty".into());
        }
        let content = {
            let runtime = self.inner.runtime.read().expect("runtime lock");
            ensure_provider_configured(&runtime.config)?;
            build_user_content(&runtime.config, &text, &attachments)?
        };
        let message = UserMessage::new(content, Utc::now().timestamp_millis());
        self.deliver(rpi_agent::AgentMessage::User(message))
    }

    pub fn abort(&self) {
        self.agent().abort();
    }

    fn agent(&self) -> Agent {
        self.inner
            .runtime
            .read()
            .expect("runtime lock")
            .agent
            .clone()
    }

    fn deliver(&self, message: AgentMessage) -> Result<(), String> {
        {
            let runtime = self.inner.runtime.read().expect("runtime lock");
            ensure_provider_configured(&runtime.config)?;
        }
        let agent = self.agent();
        if self.inner.busy.swap(true, Ordering::SeqCst) {
            // A run is active: queue as a follow-up. The loop drains it before
            // it decides to stop.
            agent.follow_up(message);
            return Ok(());
        }

        let db = self.inner.db.clone();
        let service = self.clone();
        tokio::spawn(async move {
            let run = agent.prompt_message(message).await;
            let messages = agent.state().messages;
            if let Err(e) = store::save_messages(&db, &messages) {
                error!("persist transcript: {e}");
                service.emit(ChatEvent::Error { message: e });
            }
            if let Err(e) = run {
                service.emit(ChatEvent::Error {
                    message: e.to_string(),
                });
                // A state error can happen before the loop emits AgentEnd.
                // Always close the UI's run state.
                service.emit(ChatEvent::Done { duration_ms: None });
            }
            service.inner.busy.store(false, Ordering::SeqCst);
        });
        Ok(())
    }

    fn emit(&self, event: ChatEvent) {
        let _ = self.inner.events.send(event);
    }

    fn start_event_pump(&self) {
        let mut rx = self.agent().subscribe();
        let events = self.inner.events.clone();
        let token = CancellationToken::new();
        let previous = self
            .inner
            .pump
            .lock()
            .expect("pump lock")
            .replace(token.clone());
        if let Some(previous) = previous {
            previous.cancel();
        }

        tokio::spawn(async move {
            let mut turn: u64 = 0;
            let mut run_started = Instant::now();
            let mut turn_started = Instant::now();
            loop {
                tokio::select! {
                    biased;
                    _ = token.cancelled() => break,
                    result = rx.recv() => match result {
                        Ok(event) => {
                            handle_agent_event(
                                event,
                                &events,
                                &mut turn,
                                &mut run_started,
                                &mut turn_started,
                            );
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    },
                }
            }
        });
    }

    fn start_scheduler(&self) {
        let service = self.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(1));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                interval.tick().await;
                if let Err(e) = service.tick_schedules().await {
                    warn!("schedule scheduler: {e}");
                }
            }
        });
    }

    async fn tick_schedules(&self) -> Result<(), String> {
        let now = Utc::now();
        let due = self.inner.schedules.due_before(now);
        for record in due {
            let rule = match rrule::parse(&record.rrule) {
                Ok(rule) => rule,
                Err(e) => {
                    self.emit(ChatEvent::Error {
                        message: format!("schedule {} has an invalid RRULE: {e}", record.title),
                    });
                    let _ = self.inner.schedules.clear_next(&record.id);
                    continue;
                }
            };
            let saved = match record.next_datetime() {
                Some(value) => value,
                None => continue,
            };
            let (latest_due, next) = rule.resolve_due(saved, now);
            let updated = self
                .inner
                .schedules
                .mark_fired(&record.id, latest_due.unwrap_or(saved), next)?
                .unwrap_or_else(|| record.clone());
            let Some(occurrence) = latest_due else {
                continue;
            };
            self.emit(ChatEvent::ScheduleTrigger {
                schedule: json!(updated),
                occurrence_at: occurrence.timestamp_millis(),
            });
            let text = format!(
                "[SCHEDULE REMINDER]\nschedule_id: {}\noccurrence_at: {}\nreminder_prompt: {}",
                updated.id,
                occurrence.to_rfc3339(),
                updated.prompt
            );
            let message = UserMessage::new(UserContent::Text(text), Utc::now().timestamp_millis());
            if let Err(e) = self.deliver(rpi_agent::AgentMessage::User(message)) {
                self.emit(ChatEvent::Error { message: e });
            }
        }
        Ok(())
    }
}

/// Provider ids become request identities, so keep them to a kebab form that
/// also works as a credential-name stem: a letter, then letters/digits, with
/// single hyphens between segments.
fn normalize_provider_id(raw: &str) -> Result<String, String> {
    let id = raw.trim().to_ascii_lowercase();
    if id.is_empty() {
        return Err("提供商 id 不能为空".into());
    }
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return Err("提供商 id 不能为空".into());
    };
    if !first.is_ascii_lowercase() {
        return Err("提供商 id 只能是小写字母开头的 kebab-case".into());
    }
    let mut previous_hyphen = false;
    for ch in chars {
        match ch {
            'a'..='z' | '0'..='9' => previous_hyphen = false,
            '-' if !previous_hyphen => previous_hyphen = true,
            _ => return Err("提供商 id 只能是小写字母开头的 kebab-case".into()),
        }
    }
    if previous_hyphen {
        return Err("提供商 id 只能是小写字母开头的 kebab-case".into());
    }
    Ok(id)
}

/// Trim model ids, default an empty display name to the id, and drop blanks
/// and duplicates. An empty list is valid: the picker then offers nothing and
/// the user can still send an unlisted id directly.
fn normalize_models(models: Vec<ProviderModel>) -> Vec<ProviderModel> {
    let mut seen = HashSet::new();
    models
        .into_iter()
        .filter_map(|model| {
            let id = model.id.trim().to_string();
            if id.is_empty() {
                return None;
            }
            let name = model.name.trim();
            let name = if name.is_empty() {
                id.clone()
            } else {
                name.to_string()
            };
            Some(ProviderModel { id, name })
        })
        .filter(|model| seen.insert(model.id.clone()))
        .collect()
}

/// Trim, drop blanks and duplicates from an environment-name list.
fn normalize_names(names: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    names
        .into_iter()
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .filter(|name| seen.insert(name.clone()))
        .collect()
}

fn truncate_body(body: &str, limit: usize) -> String {
    let body = body.trim();
    if body.is_empty() {
        return String::new();
    }
    let mut truncated: String = body.chars().take(limit).collect();
    if body.chars().count() > limit {
        truncated.push('…');
    }
    format!("：{truncated}")
}

fn normalize_retry_mode(mode: Option<&str>) -> Option<String> {
    match mode.map(str::trim) {
        Some("normal") => Some("normal".into()),
        Some("always") => Some("always".into()),
        _ => None,
    }
}

fn normalize_source(source: Option<&str>) -> &'static str {
    match source.map(str::trim) {
        Some("catalog") => "catalog",
        _ => "custom",
    }
}

/// Turn the composer payload into agent content: the user text, an
/// `[attachments]` listing with workspace paths, and image blocks for formats
/// the provider can read directly.
fn build_user_content(
    config: &Config,
    text: &str,
    attachments: &[AttachmentInput],
) -> Result<UserContent, String> {
    if attachments.is_empty() {
        return Ok(UserContent::Text(text.to_string()));
    }

    let uploads = config.uploads_dir();
    std::fs::create_dir_all(&uploads)
        .map_err(|e| format!("create uploads dir {}: {e}", uploads.display()))?;

    let mut listing = String::new();
    let mut images = Vec::new();
    for attachment in attachments {
        let name = safe_file_name(&attachment.name);
        let data = attachment.data.trim();
        let bytes = BASE64
            .decode(data)
            .map_err(|e| format!("decode attachment {name}: {e}"))?;
        let id = uuid::Uuid::new_v4().to_string();
        let path = uploads.join(format!("{}-{name}", &id[..8]));
        std::fs::write(&path, &bytes)
            .map_err(|e| format!("write attachment {}: {e}", path.display()))?;
        listing.push_str(&format!("\n- {name} -> {}", path.display()));
        if let Some(mime) = image_mime(&name) {
            images.push(Content::Image(ImageContent {
                kind: ImageContentType,
                data: Arc::from(data),
                mime_type: mime.to_string(),
            }));
        }
    }

    let mut combined = if text.trim().is_empty() {
        String::new()
    } else {
        text.to_string()
    };
    combined.push_str("\n[attachments]");
    combined.push_str(&listing);

    let mut blocks = vec![Content::text(combined)];
    blocks.extend(images);
    Ok(UserContent::Blocks(blocks))
}

/// Reduce a picked file name to a safe component. The browser normally sends
/// just the base name, but a hand-made request could include a path.
fn safe_file_name(raw: &str) -> String {
    let base = Path::new(raw)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("file");
    let cleaned: String = base
        .chars()
        .map(|value| {
            if value.is_control()
                || matches!(value, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            {
                '_'
            } else {
                value
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "file".to_string()
    } else {
        trimmed.to_string()
    }
}

fn image_mime(name: &str) -> Option<&'static str> {
    let extension = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// Build an agent (and its provider/tools/prompt) from one config snapshot.
/// Used both at startup and after the user saves new settings.
async fn build_runtime(
    config: Config,
    schedules: &ScheduleStore,
    events: EventSender,
    messages: Vec<AgentMessage>,
) -> Result<Runtime, String> {
    let permission = config.permission;
    let workdir = config.workdir.clone();
    let sandbox = tokio::task::spawn_blocking(move || Sandbox::new(permission, &workdir))
        .await
        .map_err(|error| format!("prepare sandbox task: {error}"))?
        .map_err(|error| format!("prepare sandbox: {error}"))?;
    let env = Arc::new(SandboxedEnv::new(
        Arc::new(OsExecutionEnv::with_cwd(config.workdir.clone())),
        sandbox,
    ));
    let env_dyn: Arc<dyn ExecutionEnv> = env.clone();
    let skill_result = crate::skills::load(&config, &env_dyn).await;
    for diagnostic in &skill_result.diagnostics {
        warn!(
            code = diagnostic.code.as_str(),
            path = %diagnostic.path,
            "skill: {}",
            diagnostic.message
        );
    }
    let skills = skill_result.skills;
    let mcp = McpManager::new(config.workdir.clone());

    let model = build_model(&config);
    let provider = Arc::new(OpenAiCompletionsProvider::with_models_without_env_api_key(
        config.provider.clone(),
        config.api_key.clone(),
        reqwest::Client::new(),
        vec![model.clone()],
    ));
    let stream_fn = async_stream_fn(move |model, ctx, opts| {
        let provider = Arc::clone(&provider);
        Box::pin(async move { provider.stream_simple(model, ctx, opts).await })
    });

    let tools = build_tools(&config, schedules, events, env, mcp.clone());
    let system_prompt = system_prompt(&config, &skills);
    let agent = AgentBuilder::new()
        .model(model)
        .thinking_level(config.thinking)
        .system_prompt(system_prompt)
        .tools(tools)
        .messages(messages)
        .session_id("xgrass-single")
        .async_stream_fn(stream_fn)
        .build()
        .map_err(|e| format!("build agent: {e}"))?;

    Ok(Runtime {
        config,
        agent,
        skills,
        mcp,
    })
}

/// Sending needs a route the user added; there is no built-in fallback
/// endpoint. An empty provider list is a valid state, so report it clearly
/// instead of silently talking to a default host.
fn ensure_provider_configured(config: &Config) -> Result<(), String> {
    if config.provider.trim().is_empty() {
        return Err("请先在设置中添加模型提供商".into());
    }
    if config.model.trim().is_empty() {
        return Err("请先在设置中选择模型".into());
    }
    Ok(())
}

fn build_model(config: &Config) -> Model {
    let mut model = Model::new(
        config.model.clone(),
        config.model.clone(),
        Api::OpenaiCompletions,
        config.provider.clone(),
        config.base_url.clone(),
    );
    model.reasoning = config.thinking != ThinkingLevel::Off;
    model.context_window = 128_000;
    model.max_tokens = 8_192;
    model.compat = Some(StreamingProtocolCompat::OpenaiCompletions(
        OpenaiCompletionsCompat {
            supports_usage_in_streaming: Some(true),
            supports_finish_reason: Some(true),
            max_tokens_field: None,
            requires_reasoning_content: Some(true),
            thinking_format: Some(OpenaiThinkingFormat::Deepseek),
            ..Default::default()
        },
    ));
    model
}

fn build_tools(
    _config: &Config,
    schedules: &ScheduleStore,
    events: EventSender,
    env: Arc<SandboxedEnv>,
    mcp: McpManager,
) -> Vec<Arc<dyn AgentTool>> {
    let env_dyn: Arc<dyn ExecutionEnv> = env.clone();
    let mut_env: Arc<dyn MutatingEnv> = env;
    let ctx = ExecutionToolContext::new(env_dyn, Some(mut_env));

    let mut tools: Vec<Arc<dyn AgentTool>> = vec![
        create_read_tool(&ctx, None),
        create_write_tool(&ctx),
        create_edit_tool(&ctx),
        create_bash_tool(&ctx, None),
    ];
    if cfg!(windows) {
        tools.push(create_powershell_tool(&ctx));
    }
    tools.push(ScheduleCreateTool::new(schedules.clone(), events.clone()));
    tools.push(ScheduleListTool::new(schedules.clone()));
    tools.push(ScheduleViewTool::new(schedules.clone()));
    tools.push(ScheduleEditTool::new(schedules.clone(), events));
    tools.push(McpListTool::new(mcp.clone()));
    tools.push(McpCallTool::new(mcp.clone()));
    tools.push(McpResourceTool::new(mcp));
    tools
}

fn permission_policy(config: &Config) -> String {
    match config.permission {
        xgrass_sandbox::SandboxMode::ReadOnly => "File policy: read-only. The OS sandbox denies every write, \
             edit, delete and directory creation, and shell commands that write files. Reading is allowed. \
             Do not attempt to bypass the sandbox."
            .to_string(),
        xgrass_sandbox::SandboxMode::WorkspaceWrite => format!(
            "File policy: workspace-write. File tools may write only under {} or the platform temp \
             directory; shell commands are confined to {} and a private temp directory. Reads are \
             allowed. Do not attempt to bypass the sandbox.",
            config.workdir.display(),
            config.workdir.display()
        ),
        xgrass_sandbox::SandboxMode::DangerFullAccess => "File policy: danger-full-access. No sandbox is \
             active; you have full filesystem access."
            .to_string(),
    }
}

fn system_prompt(config: &Config, skills: &[Skill]) -> String {
    let now = Utc::now();
    let mut prompt = format!(
        "You are Xgrass, a single-conversation desktop assistant.\n\
         Current time: {utc} UTC (local: {local}).\n\
         Workspace: {workdir}\n\
         You can read, write, edit files and run bash/powershell in the workspace.\n\
         {policy}\n\
         {boundaries}\n\n\
         Automation tasks:\n\
         - Use schedule_create when the user asks for a reminder or recurring task.\n\
         - The rrule argument is exactly two lines: DTSTART followed by RRULE.\n\
         - DTSTART is `DTSTART:YYYYMMDDTHHMMSSZ` (UTC) or `DTSTART;TZID=Area/City:YYYYMMDDTHHMMSS` (local wall time).\n\
         - One-time reminders use `FREQ=DAILY;COUNT=1`. Repeat with MINUTELY, HOURLY, DAILY, WEEKLY, MONTHLY or YEARLY.\n\
         - target must be `this_session`; this app has one conversation only.\n\
         - When a reminder fires, the user message begins with `[SCHEDULE REMINDER]`; follow the reminder_prompt and answer in the conversation.\n\
         - Never claim a reminder was created unless the schedule_create tool succeeded.\n\n\
         MCP:\n\
         - MCP configuration is read from XGRASS_MCP_CONFIG / RPI_MCP_CONFIG, `.rpi/mcp.json` in the workspace, or `~/.rpi/agent/mcp.json`.\n\
         - Use mcp_list to list configured servers or discover a server's tools.\n\
         - Use mcp_call with server/tool/arguments to invoke a discovered MCP tool.\n\
         - Use mcp_resource to list/read MCP resources.\n",
        utc = now.format("%Y-%m-%d %H:%M:%S"),
        local = chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        workdir = config.workdir.display(),
        policy = permission_policy(config),
        boundaries = "Sandbox boundaries (same as DeepSeek Harness): reads and network are not isolated; \
                      NTFS hard links are file aliases; on Windows the workspace carries a Low integrity label, \
                      so other Low-integrity processes can also write it. MCP tool calls are not confined. \
                      On Windows, the bash tool uses a compatibility token under workspace-write because MSYS2 \
                      cannot start under the strict write-restricted token; the Low label and capability grants \
                      still apply. Under read-only, Git Bash cannot start at all — use PowerShell. PowerShell and \
                      the file tools always use the strict token/fence.",
    );

    let listing = format_skills_for_system_prompt(skills);
    if !listing.is_empty() {
        prompt.push_str("\n\n");
        prompt.push_str(&listing);
    }
    prompt
}

fn handle_agent_event(
    event: AgentEvent,
    events: &broadcast::Sender<ChatEvent>,
    turn: &mut u64,
    run_started: &mut Instant,
    turn_started: &mut Instant,
) {
    match event {
        AgentEvent::AgentStart => {
            *run_started = Instant::now();
        }
        AgentEvent::TurnStart => {
            *turn += 1;
            *turn_started = Instant::now();
            let _ = events.send(ChatEvent::TurnStart { turn: *turn });
        }
        AgentEvent::MessageUpdate {
            assistant_message_event,
            ..
        } => match *assistant_message_event {
            rpi_ai::AssistantMessageEvent::ThinkingStart { .. } => {
                let _ = events.send(ChatEvent::ThinkingStart);
            }
            rpi_ai::AssistantMessageEvent::ThinkingDelta { delta, .. } => {
                let _ = events.send(ChatEvent::ThinkingDelta { delta });
            }
            rpi_ai::AssistantMessageEvent::ThinkingEnd { .. } => {
                let _ = events.send(ChatEvent::ThinkingEnd);
            }
            rpi_ai::AssistantMessageEvent::TextDelta { delta, .. } => {
                let _ = events.send(ChatEvent::TextDelta { delta });
            }
            rpi_ai::AssistantMessageEvent::Done { message, .. } => {
                let _ = events.send(ChatEvent::Context {
                    input_tokens: Some(message.usage.input.max(0) as u64),
                    output_tokens: Some(message.usage.output.max(0) as u64),
                });
            }
            rpi_ai::AssistantMessageEvent::Error { error, .. } => {
                let message = error
                    .error_message
                    .unwrap_or_else(|| "provider request failed".into());
                let _ = events.send(ChatEvent::Error { message });
            }
            _ => {}
        },
        AgentEvent::ToolExecutionStart {
            tool_call_id,
            tool_name,
            args,
        } => {
            let _ = events.send(ChatEvent::ToolStart {
                tool_call_id,
                tool_name,
                args,
            });
        }
        AgentEvent::ToolExecutionUpdate {
            tool_call_id,
            tool_name,
            args,
            partial_result,
        } => {
            let text = partial_text(&partial_result);
            let _ = events.send(ChatEvent::ToolUpdate {
                tool_call_id,
                tool_name,
                args,
                text,
            });
        }
        AgentEvent::ToolExecutionEnd {
            tool_call_id,
            tool_name,
            result,
            is_error,
        } => {
            let content = result
                .content
                .iter()
                .filter_map(|block| match block {
                    rpi_agent::types::TextContentOrImage::Text(text) => Some(text.text.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            let _ = events.send(ChatEvent::ToolEnd {
                tool_call_id,
                tool_name,
                content,
                is_error,
                details: (!result.details.is_null()).then_some(result.details),
            });
        }
        AgentEvent::TurnEnd { message, .. } => {
            if let Some(assistant) = message.as_assistant() {
                if let Some(error) = &assistant.error_message {
                    let _ = events.send(ChatEvent::Error {
                        message: error.clone(),
                    });
                }
            }
            let _ = events.send(ChatEvent::TurnEnd {
                turn: *turn,
                duration_ms: turn_started.elapsed().as_millis() as u64,
            });
        }
        AgentEvent::AgentEnd { .. } => {
            let _ = events.send(ChatEvent::Done {
                duration_ms: Some(run_started.elapsed().as_millis() as u64),
            });
        }
        AgentEvent::RetryScheduled {
            error, delay_ms, ..
        } => {
            let _ = events.send(ChatEvent::Error {
                message: format!("{error}; retrying in {delay_ms}ms"),
            });
        }
        _ => {}
    }
}

fn partial_text(result: &rpi_agent::types::AgentToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|block| match block {
            rpi_agent::types::TextContentOrImage::Text(text) => Some(text.text.clone()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("xgrass-agent-{}", uuid::Uuid::new_v4()))
    }

    fn config(dir: &Path) -> Config {
        Config {
            provider: "test".into(),
            api_key: None,
            base_url: "https://example.invalid".into(),
            model: "test-model".into(),
            thinking: ThinkingLevel::Off,
            permission: xgrass_sandbox::SandboxMode::default(),
            workdir: dir.join("agents/main/workspace"),
            data_dir: dir.to_path_buf(),
            port: 0,
        }
    }

    #[test]
    fn attachment_listing_and_image_blocks() {
        let dir = temp_dir();
        let config = config(&dir);
        let attachments = vec![
            AttachmentInput {
                name: "note.txt".into(),
                data: BASE64.encode("hello"),
            },
            AttachmentInput {
                name: "pic.png".into(),
                data: BASE64.encode([0x89, 0x50, 0x4e, 0x47]),
            },
        ];

        let content = build_user_content(&config, "看看这个", &attachments).unwrap();
        let blocks = match content {
            UserContent::Blocks(blocks) => blocks,
            other => panic!("expected blocks, got {other:?}"),
        };
        let text = match &blocks[0] {
            Content::Text(value) => &value.text,
            other => panic!("expected text block, got {other:?}"),
        };
        assert!(text.contains("看看这个"));
        assert!(text.contains("[attachments]"));
        assert!(text.contains("note.txt"));
        assert_eq!(
            blocks
                .iter()
                .filter(|block| matches!(block, Content::Image(_)))
                .count(),
            1
        );

        let uploads = config.uploads_dir();
        let copied: Vec<_> = std::fs::read_dir(&uploads)
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert_eq!(copied.len(), 2);
        let note = copied
            .iter()
            .find(|entry| entry.file_name().to_string_lossy().ends_with("-note.txt"))
            .expect("text upload");
        assert_eq!(std::fs::read_to_string(note.path()).unwrap(), "hello");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn provider_ids_are_kebab_case() {
        assert_eq!(normalize_provider_id("OpenAI").unwrap(), "openai");
        assert_eq!(normalize_provider_id("opencode-go").unwrap(), "opencode-go");
        assert!(normalize_provider_id("").is_err());
        assert!(normalize_provider_id("-openai").is_err());
        assert!(normalize_provider_id("open--ai").is_err());
        assert!(normalize_provider_id("openai-").is_err());
        assert!(normalize_provider_id("1openai").is_err());
        assert!(normalize_provider_id("open_ai").is_err());
    }

    #[test]
    fn models_drop_blanks_and_duplicates() {
        let models = normalize_models(vec![
            ProviderModel {
                id: "  ".into(),
                name: "empty".into(),
            },
            ProviderModel {
                id: "deepseek-chat".into(),
                name: "".into(),
            },
            ProviderModel {
                id: "deepseek-chat".into(),
                name: "again".into(),
            },
            ProviderModel {
                id: "deepseek-reasoner".into(),
                name: "Reasoner".into(),
            },
        ]);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].name, "deepseek-chat");
        assert_eq!(models[1].name, "Reasoner");
        assert!(normalize_models(vec![]).is_empty());
    }

    #[test]
    fn retry_mode_and_env_names_normalize() {
        assert_eq!(
            normalize_retry_mode(Some("always")).as_deref(),
            Some("always")
        );
        assert_eq!(
            normalize_retry_mode(Some("normal")).as_deref(),
            Some("normal")
        );
        assert_eq!(normalize_retry_mode(Some("")).as_deref(), None);
        assert_eq!(normalize_retry_mode(Some("other")), None);
        assert_eq!(
            normalize_names(vec![
                " AWS_REGION ".into(),
                "".into(),
                "AWS_REGION".into(),
                "AWS_DEFAULT_REGION".into(),
            ]),
            vec!["AWS_REGION".to_string(), "AWS_DEFAULT_REGION".to_string()]
        );
    }

    #[tokio::test]
    async fn an_empty_provider_list_errors_and_deepseek_is_deletable() {
        let dir = temp_dir();
        let mut cfg = config(&dir);
        cfg.provider = String::new();
        cfg.model = String::new();
        cfg.base_url = String::new();
        let service = ChatService::new(cfg).await.unwrap();

        // No built-in fallback: sending asks the user to add a provider.
        let error = service.send_user_text("你好").unwrap_err();
        assert!(error.contains("请先在设置中添加模型提供商"));

        // DeepSeek is now added like any other catalog route.
        let saved = service
            .save_provider(ProviderInput {
                id: "deepseek".into(),
                display_name: "DeepSeek".into(),
                base_url: "https://api.deepseek.com".into(),
                api_key: Some("sk-test".into()),
                models: vec![ProviderModel {
                    id: "deepseek-chat".into(),
                    name: "DeepSeek Chat".into(),
                }],
                source: Some("catalog".into()),
                env: vec!["DEEPSEEK_API_KEY".into()],
                base_url_env: vec![],
                retry_mode: None,
            })
            .await
            .unwrap();
        let provider = &saved["providers"][0];
        assert_eq!(provider["id"], "deepseek");
        assert_eq!(provider["source"], "catalog");
        assert_eq!(provider["builtin"], false);
        assert_eq!(saved["activeProvider"], "deepseek");

        // It can be removed; deleting the last row clears the selection.
        let deleted = service.delete_provider("deepseek").await.unwrap();
        assert!(deleted["providers"].as_array().unwrap().is_empty());
        assert!(deleted["activeProvider"].is_null());
        assert!(deleted["activeModel"].is_null());
        assert!(service.send_user_text("你好").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
