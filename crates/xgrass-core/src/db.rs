//! SQLite storage for settings and schedules.
//!
//! `~/.xgrass-chat/xgrass.db` uses WAL so the scheduler and a running turn can
//! write without blocking each other. Session history lives in JSONL logs, not
//! here.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};
use tracing::warn;

use crate::memory::MemoryRecord;
use crate::schedule::ScheduleRecord;
use crate::settings::{Provider, Settings};

/// One saved schedule delivery (Records tab).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleDelivery {
    pub id: String,
    pub schedule_id: String,
    pub occurred_at: i64,
    pub source: String,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS schedules (
    id   TEXT PRIMARY KEY,
    data TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS schedule_deliveries (
    id          TEXT PRIMARY KEY,
    schedule_id TEXT NOT NULL,
    occurred_at INTEGER NOT NULL,
    source      TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_schedule_deliveries_schedule
    ON schedule_deliveries (schedule_id, occurred_at);
CREATE TABLE IF NOT EXISTS memories (
    id   TEXT PRIMARY KEY,
    data TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS todos (
    seq   INTEGER PRIMARY KEY AUTOINCREMENT,
    id    TEXT NOT NULL,
    data  TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS classes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    system_prompt TEXT NOT NULL DEFAULT '',
    mcp TEXT NOT NULL DEFAULT '[]',
    tools TEXT NOT NULL DEFAULT '[]',
    skills TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS class_update_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    class_id INTEGER NOT NULL,
    sub_agent_id INTEGER NOT NULL DEFAULT 0,
    update_content TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS sub_agents (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    class_id INTEGER NOT NULL,
    name TEXT NOT NULL UNIQUE,
    status TEXT NOT NULL DEFAULT 'sleeping',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS tasks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    class_id INTEGER NOT NULL,
    sub_agent_id INTEGER NOT NULL,
    task TEXT NOT NULL,
    title TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'pending',
    session_id TEXT,
    provider TEXT,
    model TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS task_handoffs (
    task_id INTEGER PRIMARY KEY,
    source_session_id TEXT NOT NULL,
    payload TEXT NOT NULL,
    created_at TEXT NOT NULL
);
";

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
    path: PathBuf,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create data dir {}: {e}", parent.display()))?;
        }
        let conn =
            Connection::open(path).map_err(|e| format!("open database {}: {e}", path.display()))?;
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|e| format!("configure database {}: {e}", path.display()))?;
        // Scratch files must not go through `%TEMP%`: this profile denies
        // CreateFile there (os error 5), and SQLite reports that as
        // "unable to open database file".
        conn.execute_batch("PRAGMA temp_store=MEMORY; PRAGMA foreign_keys=ON;")
            .map_err(|e| format!("configure database {}: {e}", path.display()))?;
        configure_journal(&conn, path)?;
        conn.execute_batch(SCHEMA)
            .map_err(|e| format!("create database schema {}: {e}", path.display()))?;
        // Tasks gained an optional worker route after the first release; add
        // the columns to older databases instead of dropping task history.
        add_column_if_missing(&conn, "tasks", "provider", "TEXT")?;
        add_column_if_missing(&conn, "tasks", "model", "TEXT")?;
        add_column_if_missing(&conn, "tasks", "title", "TEXT NOT NULL DEFAULT ''")?;
        add_manual_tasks_table(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            path: path.to_path_buf(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Borrow the shared connection for sibling modules that own their schema
    /// slice (classes, sub-agents and tasks).
    pub(crate) fn connection(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().expect("database lock")
    }

    // ------------------------------------------------------------- settings

    pub fn load_settings(&self) -> Result<Settings, String> {
        let conn = self.conn.lock().expect("database lock");
        let mut statement = conn
            .prepare("SELECT key, value FROM settings")
            .map_err(|e| format!("prepare settings read: {e}"))?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| format!("read settings: {e}"))?;
        let mut settings = Settings::default();
        for row in rows {
            let (key, value) = row.map_err(|e| format!("read settings row: {e}"))?;
            match key.as_str() {
                "provider" => settings.provider = Some(value),
                "model" => settings.model = Some(value),
                "api_key" => settings.api_key = Some(value),
                "base_url" => settings.base_url = Some(value),
                "workdir" => settings.workdir = Some(value),
                "thinking" => settings.thinking = Some(value),
                "permission" => settings.permission = Some(value),
                "theme" => settings.theme = Some(value),
                "palette" => {
                    settings.palette =
                        Some(crate::settings::effective_palette(Some(value.as_str())).to_string())
                }
                "locale" => settings.locale = Some(value),
                "busySend" => settings.busy_send = Some(value),
                "afterDispatch" => settings.after_dispatch = Some(value),
                "multiTask" => settings.multi_task = Some(value),
                "onCrashTasks" => settings.on_crash_tasks = Some(value),
                "onInterrupt" => settings.on_interrupt = Some(value),
                "imageRead" => settings.image_read = Some(value),
                "screenshotShortcut" => settings.screenshot_shortcut = Some(value),
                "fontSize" => settings.font_size = Some(value),
                "transcriptView" => settings.transcript_view = Some(value),
                "collapseTiming" => settings.collapse_timing = Some(value),
                "foldedReplies" => settings.folded_replies = Some(value),
                "codeBlockCollapsed" => settings.code_block_collapsed = Some(value != "0"),
                "allowUnlimitedThinking" => settings.allow_unlimited_thinking = Some(value != "0"),
                "previewMode" => settings.preview_mode = Some(value),
                "linkOpen" => settings.link_open = Some(value),
                "ttsVoice" => settings.tts_voice = Some(value),
                "ttsMix" => settings.tts_mix = Some(value),
                "autoTts" => settings.auto_tts = Some(value != "0"),
                "autoTtsModel" => settings.auto_tts_model = Some(value),
                "autoAsrModel" => settings.auto_asr_model = Some(value),
                "autoAsrSend" => settings.auto_asr_send = Some(value != "0"),
                "webSearchProvider" => settings.web_search_provider = Some(value),
                "webSearchMode" => settings.web_search_mode = Some(value),
                "webSearchApiKey" => settings.web_search_api_key = Some(value),
                "browserEnabled" => settings.browser_enabled = Some(value != "0"),
                "browserHeadless" => settings.browser_headless = Some(value != "0"),
                "browserExecutablePath" => settings.browser_executable_path = Some(value),
                "browserPersistLogin" => settings.browser_persist_login = Some(value != "0"),
                "browserAutoApprove" => settings.browser_auto_approve = Some(value),
                "browserAlwaysAllowOrigins" => match serde_json::from_str::<Vec<String>>(&value) {
                    Ok(origins) => settings.browser_always_allow_origins = origins,
                    Err(error) => warn!("skip invalid browserAlwaysAllowOrigins setting: {error}"),
                },
                "cuaEnabled" => settings.cua_enabled = Some(value != "0"),
                "cuaAllowSystemInput" => settings.cua_allow_system_input = Some(value != "0"),
                "cuaAutoApprove" => settings.cua_auto_approve = Some(value),
                "cuaAlwaysAllowApps" => match serde_json::from_str::<Vec<String>>(&value) {
                    Ok(apps) => settings.cua_always_allow_apps = apps,
                    Err(error) => warn!("skip invalid cuaAlwaysAllowApps setting: {error}"),
                },
                "cuaShowPreview" => settings.cua_show_preview = Some(value != "0"),
                "cuaShowAnimations" => settings.cua_show_animations = Some(value != "0"),
                // An empty value is meaningful here: it records an explicit
                // switch-off so the environment proxy does not come back.
                "httpProxy" => settings.http_proxy = Some(value),
                "contextSizeK" => {
                    if let Ok(size) = value.trim().parse::<u32>() {
                        settings.context_size_k = Some(size);
                    }
                }
                "workerContextSizeK" => {
                    if let Ok(size) = value.trim().parse::<u32>() {
                        settings.worker_context_size_k = Some(size);
                    }
                }
                "appSplitRatio" => {
                    if let Ok(ratio) = value.trim().parse::<f64>() {
                        if ratio.is_finite() {
                            settings.app_split_ratio = Some(ratio.clamp(0.25, 0.75));
                        }
                    }
                }
                "activeProvider" => settings.active_provider = Some(value),
                "activeModel" => settings.active_model = Some(value),
                "workerModels" => {
                    match serde_json::from_str::<Vec<crate::settings::WorkerModel>>(&value) {
                        Ok(models) => settings.worker_models = models,
                        Err(error) => warn!("skip invalid workerModels setting: {error}"),
                    }
                }
                "providers" => match serde_json::from_str::<Vec<Provider>>(&value) {
                    Ok(providers) => settings.providers = providers,
                    Err(error) => warn!("skip invalid providers setting: {error}"),
                },
                _ => {}
            }
        }
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<(), String> {
        let mut fields: Vec<(&'static str, String)> = Vec::new();
        push_field(&mut fields, "workdir", &settings.workdir);
        push_field(&mut fields, "thinking", &settings.thinking);
        push_field(&mut fields, "permission", &settings.permission);
        push_field(&mut fields, "theme", &settings.theme);
        push_field(&mut fields, "palette", &settings.palette);
        push_field(&mut fields, "locale", &settings.locale);
        push_field(&mut fields, "busySend", &settings.busy_send);
        push_field(&mut fields, "afterDispatch", &settings.after_dispatch);
        push_field(&mut fields, "multiTask", &settings.multi_task);
        push_field(&mut fields, "onCrashTasks", &settings.on_crash_tasks);
        push_field(&mut fields, "onInterrupt", &settings.on_interrupt);
        push_field(&mut fields, "imageRead", &settings.image_read);
        push_field(
            &mut fields,
            "screenshotShortcut",
            &settings.screenshot_shortcut,
        );
        push_field(&mut fields, "fontSize", &settings.font_size);
        push_field(&mut fields, "transcriptView", &settings.transcript_view);
        push_field(&mut fields, "collapseTiming", &settings.collapse_timing);
        push_field(&mut fields, "foldedReplies", &settings.folded_replies);
        if let Some(value) = settings.code_block_collapsed {
            fields.push(("codeBlockCollapsed", bool_field(value)));
        }
        if let Some(value) = settings.allow_unlimited_thinking {
            fields.push(("allowUnlimitedThinking", bool_field(value)));
        }
        push_field(&mut fields, "previewMode", &settings.preview_mode);
        push_field(&mut fields, "linkOpen", &settings.link_open);
        push_field(&mut fields, "ttsVoice", &settings.tts_voice);
        push_field(&mut fields, "ttsMix", &settings.tts_mix);
        if let Some(value) = settings.auto_tts {
            fields.push(("autoTts", bool_field(value)));
        }
        push_field(&mut fields, "autoTtsModel", &settings.auto_tts_model);
        push_field(&mut fields, "autoAsrModel", &settings.auto_asr_model);
        if let Some(value) = settings.auto_asr_send {
            fields.push(("autoAsrSend", bool_field(value)));
        }
        push_field(
            &mut fields,
            "webSearchProvider",
            &settings.web_search_provider,
        );
        push_field(&mut fields, "webSearchMode", &settings.web_search_mode);
        push_field(&mut fields, "webSearchApiKey", &settings.web_search_api_key);
        if let Some(value) = settings.browser_enabled {
            fields.push(("browserEnabled", bool_field(value)));
        }
        if let Some(value) = settings.browser_headless {
            fields.push(("browserHeadless", bool_field(value)));
        }
        push_field(
            &mut fields,
            "browserExecutablePath",
            &settings.browser_executable_path,
        );
        if let Some(value) = settings.browser_persist_login {
            fields.push(("browserPersistLogin", bool_field(value)));
        }
        push_field(
            &mut fields,
            "browserAutoApprove",
            &settings.browser_auto_approve,
        );
        {
            let origins = serde_json::to_string(&settings.browser_always_allow_origins)
                .map_err(|e| format!("serialize browser always-allow origins: {e}"))?;
            fields.push(("browserAlwaysAllowOrigins", origins));
        }
        if let Some(value) = settings.cua_enabled {
            fields.push(("cuaEnabled", bool_field(value)));
        }
        if let Some(value) = settings.cua_allow_system_input {
            fields.push(("cuaAllowSystemInput", bool_field(value)));
        }
        push_field(&mut fields, "cuaAutoApprove", &settings.cua_auto_approve);
        {
            let apps = serde_json::to_string(&settings.cua_always_allow_apps)
                .map_err(|e| format!("serialize cua always-allow apps: {e}"))?;
            fields.push(("cuaAlwaysAllowApps", apps));
        }
        if let Some(value) = settings.cua_show_preview {
            fields.push(("cuaShowPreview", bool_field(value)));
        }
        if let Some(value) = settings.cua_show_animations {
            fields.push(("cuaShowAnimations", bool_field(value)));
        }
        // Keep an explicit blank so switching the proxy off stays off.
        if let Some(value) = settings.http_proxy.as_deref() {
            fields.push(("httpProxy", value.trim().to_string()));
        }
        if let Some(value) = settings.context_size_k {
            fields.push(("contextSizeK", value.to_string()));
        }
        if let Some(value) = settings.worker_context_size_k {
            fields.push(("workerContextSizeK", value.to_string()));
        }
        if let Some(value) = settings.app_split_ratio {
            if value.is_finite() {
                fields.push(("appSplitRatio", value.clamp(0.25, 0.75).to_string()));
            }
        }
        push_field(&mut fields, "activeProvider", &settings.active_provider);
        push_field(&mut fields, "activeModel", &settings.active_model);
        if !settings.worker_models.is_empty() {
            let worker_models = serde_json::to_string(&settings.worker_models)
                .map_err(|e| format!("serialize worker models: {e}"))?;
            fields.push(("workerModels", worker_models));
        }
        if settings.providers.is_empty() {
            push_field(&mut fields, "provider", &settings.provider);
            push_field(&mut fields, "model", &settings.model);
            push_field(&mut fields, "api_key", &settings.api_key);
            push_field(&mut fields, "base_url", &settings.base_url);
        } else {
            let providers = serde_json::to_string(&settings.providers)
                .map_err(|e| format!("serialize providers: {e}"))?;
            fields.push(("providers", providers));
        }
        let mut conn = self.conn.lock().expect("database lock");
        let transaction = conn
            .transaction()
            .map_err(|e| format!("begin settings transaction: {e}"))?;
        transaction
            .execute("DELETE FROM settings", [])
            .map_err(|e| format!("clear settings: {e}"))?;
        {
            let mut statement = transaction
                .prepare("INSERT INTO settings (key, value) VALUES (?1, ?2)")
                .map_err(|e| format!("prepare settings insert: {e}"))?;
            for (key, value) in fields {
                statement
                    .execute(params![key, value])
                    .map_err(|e| format!("save setting {key}: {e}"))?;
            }
        }
        transaction
            .commit()
            .map_err(|e| format!("commit settings: {e}"))
    }

    // ------------------------------------------------------------ schedules

    pub fn load_schedules(&self) -> Vec<ScheduleRecord> {
        let conn = self.conn.lock().expect("database lock");
        let mut statement = match conn.prepare("SELECT data FROM schedules") {
            Ok(statement) => statement,
            Err(error) => {
                warn!("load schedules: {error}");
                return Vec::new();
            }
        };
        let rows = statement.query_map([], |row| row.get::<_, String>(0));
        let Ok(rows) = rows else {
            warn!("load schedules: query failed");
            return Vec::new();
        };
        let mut records = Vec::new();
        for row in rows {
            match row {
                Ok(text) => match serde_json::from_str::<ScheduleRecord>(&text) {
                    Ok(record) => records.push(record),
                    Err(error) => warn!("skip invalid schedule row: {error}"),
                },
                Err(error) => warn!("read schedule row: {error}"),
            }
        }
        records
    }

    pub fn save_schedules(&self, records: &[ScheduleRecord]) -> Result<(), String> {
        let mut conn = self.conn.lock().expect("database lock");
        let transaction = conn
            .transaction()
            .map_err(|e| format!("begin schedules transaction: {e}"))?;
        transaction
            .execute("DELETE FROM schedules", [])
            .map_err(|e| format!("clear schedules: {e}"))?;
        {
            let mut statement = transaction
                .prepare("INSERT INTO schedules (id, data) VALUES (?1, ?2)")
                .map_err(|e| format!("prepare schedule insert: {e}"))?;
            for record in records {
                let text = serde_json::to_string(record)
                    .map_err(|e| format!("serialize schedule: {e}"))?;
                statement
                    .execute(params![record.id, text])
                    .map_err(|e| format!("insert schedule: {e}"))?;
            }
        }
        transaction
            .commit()
            .map_err(|e| format!("commit schedules: {e}"))
    }

    pub fn insert_schedule_delivery(&self, delivery: &ScheduleDelivery) -> Result<(), String> {
        let conn = self.conn.lock().expect("database lock");
        conn.execute(
            "INSERT INTO schedule_deliveries (id, schedule_id, occurred_at, source) VALUES (?1, ?2, ?3, ?4)",
            params![
                delivery.id,
                delivery.schedule_id,
                delivery.occurred_at,
                delivery.source
            ],
        )
        .map_err(|e| format!("insert schedule delivery: {e}"))?;
        Ok(())
    }

    pub fn prune_schedule_deliveries(
        &self,
        schedule_id: &str,
        cutoff_ms: i64,
        keep: usize,
    ) -> Result<(), String> {
        let conn = self.conn.lock().expect("database lock");
        conn.execute(
            "DELETE FROM schedule_deliveries
             WHERE schedule_id = ?1
               AND (occurred_at < ?2
                    OR id NOT IN (
                        SELECT id FROM schedule_deliveries
                        WHERE schedule_id = ?1
                        ORDER BY occurred_at DESC, rowid DESC
                        LIMIT ?3
                    ))",
            params![schedule_id, cutoff_ms, keep as i64],
        )
        .map_err(|e| format!("prune schedule deliveries: {e}"))?;
        Ok(())
    }

    pub fn delete_schedule_deliveries(&self, schedule_id: &str) -> Result<(), String> {
        let conn = self.conn.lock().expect("database lock");
        conn.execute(
            "DELETE FROM schedule_deliveries WHERE schedule_id = ?1",
            params![schedule_id],
        )
        .map_err(|e| format!("delete schedule deliveries: {e}"))?;
        Ok(())
    }

    pub fn load_schedule_deliveries(
        &self,
        schedule_id: &str,
        limit: usize,
    ) -> Result<Vec<ScheduleDelivery>, String> {
        let conn = self.conn.lock().expect("database lock");
        let mut statement = conn
            .prepare(
                "SELECT id, schedule_id, occurred_at, source
                 FROM schedule_deliveries
                 WHERE schedule_id = ?1
                 ORDER BY occurred_at DESC, rowid DESC
                 LIMIT ?2",
            )
            .map_err(|e| format!("prepare schedule deliveries: {e}"))?;
        let rows = statement
            .query_map(params![schedule_id, limit as i64], |row| {
                Ok(ScheduleDelivery {
                    id: row.get(0)?,
                    schedule_id: row.get(1)?,
                    occurred_at: row.get(2)?,
                    source: row.get(3)?,
                })
            })
            .map_err(|e| format!("read schedule deliveries: {e}"))?;
        let mut deliveries = Vec::new();
        for row in rows {
            deliveries.push(row.map_err(|e| format!("read schedule delivery row: {e}"))?);
        }
        Ok(deliveries)
    }

    // -------------------------------------------------------------- memories

    pub fn load_memories(&self) -> Vec<MemoryRecord> {
        let conn = self.conn.lock().expect("database lock");
        let mut statement = match conn.prepare("SELECT data FROM memories") {
            Ok(statement) => statement,
            Err(error) => {
                warn!("load memories: {error}");
                return Vec::new();
            }
        };
        let rows = statement.query_map([], |row| row.get::<_, String>(0));
        let Ok(rows) = rows else {
            warn!("load memories: query failed");
            return Vec::new();
        };
        let mut records = Vec::new();
        for row in rows {
            match row {
                Ok(text) => match serde_json::from_str::<MemoryRecord>(&text) {
                    Ok(record) => records.push(record),
                    Err(error) => warn!("skip invalid memory row: {error}"),
                },
                Err(error) => warn!("read memory row: {error}"),
            }
        }
        records.sort_by_key(|record| (record.created_at, record.id.clone()));
        records
    }

    pub fn save_memories(&self, records: &[MemoryRecord]) -> Result<(), String> {
        let mut conn = self.conn.lock().expect("database lock");
        let transaction = conn
            .transaction()
            .map_err(|e| format!("begin memories transaction: {e}"))?;
        transaction
            .execute("DELETE FROM memories", [])
            .map_err(|e| format!("clear memories: {e}"))?;
        {
            let mut statement = transaction
                .prepare("INSERT INTO memories (id, data) VALUES (?1, ?2)")
                .map_err(|e| format!("prepare memory insert: {e}"))?;
            for record in records {
                let text =
                    serde_json::to_string(record).map_err(|e| format!("serialize memory: {e}"))?;
                statement
                    .execute(params![record.id, text])
                    .map_err(|e| format!("insert memory: {e}"))?;
            }
        }
        transaction
            .commit()
            .map_err(|e| format!("commit memories: {e}"))
    }

    // ----------------------------------------------------------------- todos

    /// Load the persisted Cursor todo checklist in insertion order.
    pub fn load_todos(&self) -> Vec<xgrass_harness::plan_todo::TodoItem> {
        let conn = self.conn.lock().expect("database lock");
        let mut statement = match conn.prepare("SELECT data FROM todos ORDER BY seq") {
            Ok(statement) => statement,
            Err(error) => {
                warn!("load todos: {error}");
                return Vec::new();
            }
        };
        let rows = statement.query_map([], |row| row.get::<_, String>(0));
        let Ok(rows) = rows else {
            warn!("load todos: query failed");
            return Vec::new();
        };
        let mut todos = Vec::new();
        for row in rows {
            match row {
                Ok(text) => {
                    match serde_json::from_str::<xgrass_harness::plan_todo::TodoItem>(&text) {
                        Ok(item) => todos.push(item),
                        Err(error) => warn!("skip invalid todo row: {error}"),
                    }
                }
                Err(error) => warn!("read todo row: {error}"),
            }
        }
        todos
    }

    /// Replace the persisted checklist with `todos`.
    pub fn save_todos(&self, todos: &[xgrass_harness::plan_todo::TodoItem]) -> Result<(), String> {
        let mut conn = self.conn.lock().expect("database lock");
        let transaction = conn
            .transaction()
            .map_err(|e| format!("begin todos transaction: {e}"))?;
        transaction
            .execute("DELETE FROM todos", [])
            .map_err(|e| format!("clear todos: {e}"))?;
        {
            let mut statement = transaction
                .prepare("INSERT INTO todos (id, data) VALUES (?1, ?2)")
                .map_err(|e| format!("prepare todo insert: {e}"))?;
            for item in todos {
                let text =
                    serde_json::to_string(item).map_err(|e| format!("serialize todo: {e}"))?;
                statement
                    .execute(params![item.id, text])
                    .map_err(|e| format!("insert todo: {e}"))?;
            }
        }
        transaction
            .commit()
            .map_err(|e| format!("commit todos: {e}"))
    }

    // ----------------------------------------------------------------- meta

    pub fn meta_get(&self, key: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().expect("database lock");
        conn.query_row(
            "SELECT value FROM meta WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("read meta {key}: {e}"))
    }

    pub fn meta_set(&self, key: &str, value: &str) -> Result<(), String> {
        let conn = self.conn.lock().expect("database lock");
        conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )
        .map_err(|e| format!("write meta {key}: {e}"))?;
        Ok(())
    }
}

/// Add a nullable column when an older database predates it. SQLite has no
/// `ADD COLUMN IF NOT EXISTS`; a duplicate-column error means it is already
/// there, which is the normal path for every launch after the upgrade.
/// Tasks the user created by hand. The marker outlives the `draft` status so
/// follow-ups and restarts keep treating the task as user-owned.
fn add_manual_tasks_table(conn: &Connection) -> Result<(), String> {
    let exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'manual_tasks')",
            [],
            |row| row.get(0),
        )
        .map_err(|e| format!("check manual_tasks: {e}"))?;
    if exists {
        return Ok(());
    }
    // Drafts started before this table existed are recognizable because the
    // draft and its dedicated `task` / `task-N` instance share one timestamp.
    conn.execute_batch(
        "BEGIN IMMEDIATE;
         CREATE TABLE IF NOT EXISTS manual_tasks (task_id INTEGER PRIMARY KEY);
         INSERT OR IGNORE INTO manual_tasks (task_id)
             SELECT t.id FROM tasks t JOIN sub_agents s ON s.id = t.sub_agent_id
             WHERE t.created_at = s.created_at
               AND (s.name = 'task' OR s.name GLOB 'task-[0-9]*')
               AND t.id = (SELECT MIN(f.id) FROM tasks f WHERE f.sub_agent_id = s.id);
         COMMIT;",
    )
    .map_err(|e| format!("create manual_tasks: {e}"))
}

fn add_column_if_missing(
    conn: &Connection,
    table: &str,
    column: &str,
    declaration: &str,
) -> Result<(), String> {
    let sql = format!("ALTER TABLE {table} ADD COLUMN {column} {declaration}");
    match conn.execute(&sql, []) {
        Ok(_) => Ok(()),
        Err(error) if error.to_string().contains("duplicate column name") => Ok(()),
        Err(error) => Err(format!("add {table}.{column}: {error}")),
    }
}

/// Prefer WAL so the scheduler and a turn can write together. Creating the/// `-wal`/`-shm` sidecars is what fails on this Windows profile (and any
/// folder the process cannot create files in); fall back rather than crash
/// the whole app at setup.
fn configure_journal(conn: &Connection, path: &Path) -> Result<(), String> {
    match conn.execute_batch("PRAGMA journal_mode=WAL;") {
        Ok(()) => Ok(()),
        Err(error) => {
            warn!(
                path = %path.display(),
                "WAL journal unavailable ({error}); trying DELETE"
            );
            match conn.execute_batch("PRAGMA journal_mode=DELETE;") {
                Ok(()) => Ok(()),
                Err(delete_error) => {
                    warn!(
                        path = %path.display(),
                        "DELETE journal unavailable ({delete_error}); using MEMORY"
                    );
                    conn.execute_batch("PRAGMA journal_mode=MEMORY;")
                        .map_err(|e| format!("configure database {}: {e}", path.display()))
                }
            }
        }
    }
}

fn push_field(fields: &mut Vec<(&'static str, String)>, key: &'static str, value: &Option<String>) {
    if let Some(value) = value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        fields.push((key, value.to_string()));
    }
}

fn bool_field(value: bool) -> String {
    if value {
        "1".into()
    } else {
        "0".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("xgrass-db-{}", Uuid::new_v4()))
    }

    #[test]
    fn stored_palette_is_loaded_and_normalized_without_rewriting_or_changing_font_size() {
        let dir = temp_dir();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        db.conn
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO settings (key, value) VALUES ('palette', 'ocean'), ('fontSize', '14')",
                [],
            )
            .unwrap();
        let stored_palette = || {
            db.conn
                .lock()
                .unwrap()
                .query_row(
                    "SELECT value FROM settings WHERE key = 'palette'",
                    [],
                    |row| row.get::<_, String>(0),
                )
                .unwrap()
        };
        let mut settings = db.load_settings().unwrap();
        assert_eq!(settings.palette.as_deref(), Some("ocean"));
        assert_eq!(settings.font_size_px(), 14);
        assert_eq!(stored_palette(), "ocean");

        settings.merge(Settings {
            palette: Some("forest".into()),
            ..Settings::default()
        });
        assert_eq!(settings.palette.as_deref(), Some("forest"));
        db.save_settings(&settings).unwrap();
        assert_eq!(stored_palette(), "forest");

        settings.merge(Settings {
            palette: Some("unknown".into()),
            ..Settings::default()
        });
        assert_eq!(settings.palette.as_deref(), Some("forest"));

        settings.palette = Some("unknown".into());
        db.save_settings(&settings).unwrap();
        assert_eq!(stored_palette(), "unknown");
        let reloaded = db.load_settings().unwrap();
        assert_eq!(reloaded.palette.as_deref(), Some("neutral"));
        assert_eq!(reloaded.font_size_px(), 14);
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn round_trips_settings_and_schedules() {
        let dir = temp_dir();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();

        let settings = Settings {
            providers: vec![Provider {
                id: "deepseek".into(),
                display_name: "DeepSeek".into(),
                base_url: "https://api.deepseek.com".into(),
                api_key: Some("sk-test".into()),
                models: vec![crate::settings::ProviderModel {
                    id: "deepseek-chat".into(),
                    name: "DeepSeek Chat".into(),
                    reasoning_efforts: None,
                    context_window: None,
                    detected_context_window: None,
                }],
                builtin: false,
                source: "catalog".into(),
                ..Provider::default()
            }],
            active_provider: Some("deepseek".into()),
            active_model: Some("deepseek-chat".into()),
            worker_models: vec![crate::settings::WorkerModel::new(
                "deepseek",
                "deepseek-chat",
            )],
            theme: Some("dark".into()),
            palette: Some("warm".into()),
            locale: Some("en".into()),
            busy_send: Some("now".into()),
            after_dispatch: Some("wait".into()),
            on_crash_tasks: Some("continue".into()),
            on_interrupt: Some("message".into()),
            image_read: Some("direct".into()),
            screenshot_shortcut: Some("Control+Shift+S".into()),
            font_size: Some("16".into()),
            transcript_view: Some("compact".into()),
            collapse_timing: Some("next-input".into()),
            folded_replies: Some("final".into()),
            web_search_provider: Some("brave".into()),
            web_search_mode: Some("balanced".into()),
            web_search_api_key: Some("sk-search".into()),
            context_size_k: Some(64),
            worker_context_size_k: Some(32),
            http_proxy: Some("socks5://127.0.0.1:1080".into()),
            browser_auto_approve: Some("ask".into()),
            browser_always_allow_origins: vec!["https://example.com".into()],
            cua_auto_approve: Some("always".into()),
            cua_always_allow_apps: vec!["C:\\Windows\\notepad.exe".into()],
            ..Settings::default()
        };
        db.save_settings(&settings).unwrap();
        let loaded = db.load_settings().unwrap();
        assert_eq!(loaded.active_model.as_deref(), Some("deepseek-chat"));
        assert_eq!(
            loaded.http_proxy.as_deref(),
            Some("socks5://127.0.0.1:1080")
        );
        assert_eq!(loaded.providers.len(), 1);
        assert_eq!(loaded.providers[0].api_key.as_deref(), Some("sk-test"));
        assert_eq!(
            loaded.worker_models,
            vec![crate::settings::WorkerModel::new(
                "deepseek",
                "deepseek-chat"
            )]
        );
        assert_eq!(loaded.theme.as_deref(), Some("dark"));
        assert_eq!(loaded.palette.as_deref(), Some("warm"));
        assert_eq!(loaded.busy_send_name(), "now");
        assert_eq!(loaded.after_dispatch_name(), "wait");
        assert_eq!(loaded.on_crash_tasks_name(), "continue");
        assert_eq!(loaded.on_interrupt_name(), "message");
        assert_eq!(loaded.image_read_name(), "direct");
        assert_eq!(loaded.screenshot_shortcut_name(), "Control+Shift+S");
        assert_eq!(loaded.font_size_px(), 16);
        assert_eq!(loaded.transcript_view_name(), "compact");
        assert_eq!(loaded.collapse_timing_name(), "next-input");
        assert_eq!(loaded.folded_replies_name(), "final");
        assert_eq!(loaded.context_size_k(), 64);
        assert_eq!(loaded.worker_context_size_k(), 32);
        assert_eq!(loaded.browser_auto_approve_name(), "ask");
        assert_eq!(
            loaded.browser_always_allow_origins,
            vec!["https://example.com".to_string()]
        );
        assert_eq!(loaded.cua_auto_approve_name(), "always");
        assert_eq!(
            loaded.cua_always_allow_apps,
            vec!["C:\\Windows\\notepad.exe".to_string()]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_explicitly_empty_proxy_stays_disabled() {
        let dir = temp_dir();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        let settings = Settings {
            http_proxy: Some(String::new()),
            ..Settings::default()
        };
        db.save_settings(&settings).unwrap();
        assert_eq!(db.load_settings().unwrap().http_proxy.as_deref(), Some(""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn round_trips_todos_in_order() {
        use xgrass_harness::plan_todo::{TodoItem, TodoStatus};
        let dir = temp_dir();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        assert!(db.load_todos().is_empty());
        let todos = vec![
            TodoItem {
                id: "a".into(),
                content: "one".into(),
                status: TodoStatus::Completed,
            },
            TodoItem {
                id: "b".into(),
                content: "two".into(),
                status: TodoStatus::InProgress,
            },
        ];
        db.save_todos(&todos).unwrap();
        let loaded = db.load_todos();
        assert_eq!(loaded, todos);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn orchestration_tables_are_created() {
        let dir = temp_dir();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        let conn = db.conn.lock().unwrap();
        for name in ["classes", "class_update_log", "sub_agents", "tasks"] {
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                    params![name],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(count, 1, "missing table {name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_messages_table_is_created() {
        let dir = temp_dir();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        let conn = db.conn.lock().unwrap();
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='messages'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
