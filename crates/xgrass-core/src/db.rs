//! SQLite storage for the single conversation, settings and schedules.
//!
//! `~/.xgrass-chat/xgrass.db` uses WAL so the scheduler and a running turn can
//! write without blocking each other. Legacy JSON files from older builds are
//! imported once, when the matching table is still empty.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rpi_agent::AgentMessage;
use rusqlite::{params, Connection, OptionalExtension};
use tracing::warn;

use crate::schedule::ScheduleRecord;
use crate::settings::{Provider, Settings};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS messages (
    seq  INTEGER PRIMARY KEY AUTOINCREMENT,
    data TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS schedules (
    id   TEXT PRIMARY KEY,
    data TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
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
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")
            .map_err(|e| format!("configure database: {e}"))?;
        conn.execute_batch(SCHEMA)
            .map_err(|e| format!("create database schema: {e}"))?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            path: path.to_path_buf(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    // ------------------------------------------------------------- messages

    pub fn load_messages(&self) -> Vec<AgentMessage> {
        let conn = self.conn.lock().expect("database lock");
        let mut statement = match conn.prepare("SELECT data FROM messages ORDER BY seq") {
            Ok(statement) => statement,
            Err(error) => {
                warn!("load messages: {error}");
                return Vec::new();
            }
        };
        let rows = statement.query_map([], |row| row.get::<_, String>(0));
        let Ok(rows) = rows else {
            warn!("load messages: query failed");
            return Vec::new();
        };
        let mut messages = Vec::new();
        for row in rows {
            match row {
                Ok(text) => match serde_json::from_str::<AgentMessage>(&text) {
                    Ok(message) => messages.push(message),
                    Err(error) => warn!("skip invalid message row: {error}"),
                },
                Err(error) => warn!("read message row: {error}"),
            }
        }
        messages
    }

    pub fn save_messages(&self, messages: &[AgentMessage]) -> Result<(), String> {
        let mut conn = self.conn.lock().expect("database lock");
        let transaction = conn
            .transaction()
            .map_err(|e| format!("begin messages transaction: {e}"))?;
        transaction
            .execute("DELETE FROM messages", [])
            .map_err(|e| format!("clear messages: {e}"))?;
        {
            let mut statement = transaction
                .prepare("INSERT INTO messages (data) VALUES (?1)")
                .map_err(|e| format!("prepare message insert: {e}"))?;
            for message in messages {
                let text = serde_json::to_string(message)
                    .map_err(|e| format!("serialize message: {e}"))?;
                statement
                    .execute(params![text])
                    .map_err(|e| format!("insert message: {e}"))?;
            }
        }
        transaction
            .commit()
            .map_err(|e| format!("commit messages: {e}"))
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
                "palette" => settings.palette = Some(value),
                "locale" => settings.locale = Some(value),
                "busySend" => settings.busy_send = Some(value),
                "fontSize" => settings.font_size = Some(value),
                "webSearchProvider" => settings.web_search_provider = Some(value),
                "webSearchMode" => settings.web_search_mode = Some(value),
                "webSearchApiKey" => settings.web_search_api_key = Some(value),
                "activeProvider" => settings.active_provider = Some(value),
                "activeModel" => settings.active_model = Some(value),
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
        push_field(&mut fields, "fontSize", &settings.font_size);
        push_field(
            &mut fields,
            "webSearchProvider",
            &settings.web_search_provider,
        );
        push_field(&mut fields, "webSearchMode", &settings.web_search_mode);
        push_field(&mut fields, "webSearchApiKey", &settings.web_search_api_key);
        push_field(&mut fields, "activeProvider", &settings.active_provider);
        push_field(&mut fields, "activeModel", &settings.active_model);
        if settings.providers.is_empty() {
            // Transitional: a legacy `settings.json` import has not been
            // converted yet. Once providers exist the old columns disappear.
            push_field(&mut fields, "provider", &settings.provider);
            push_field(&mut fields, "model", &settings.model);
            push_field(&mut fields, "api_key", &settings.api_key);
            push_field(&mut fields, "base_url", &settings.base_url);
        } else {
            let providers = serde_json::to_string(&settings.providers)
                .map_err(|e| format!("serialize providers: {e}"))?;
            fields.push(("providers", providers));
        }
        // The providers blob is the source of truth once migration has run.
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

    // ------------------------------------------------------------- migration

    /// Import `transcript.json`, `settings.json` and `schedules.json` from
    /// builds that stored plain files. A `meta` marker makes this happen once
    /// per database, so clearing a table later never resurrects old data.
    pub fn migrate_legacy(&self, data_dir: &Path) -> Result<(), String> {
        if self.meta_get("legacy_imported")?.is_some() {
            return Ok(());
        }

        if self.count("messages")? == 0 {
            let path = data_dir.join("transcript.json");
            if let Ok(text) = std::fs::read_to_string(&path) {
                if !text.trim().is_empty() {
                    match serde_json::from_str::<Vec<AgentMessage>>(&text) {
                        Ok(messages) => self.save_messages(&messages)?,
                        Err(error) => warn!("import {}: {error}", path.display()),
                    }
                }
            }
        }

        if self.count("settings")? == 0 {
            let path = data_dir.join("settings.json");
            if let Ok(text) = std::fs::read_to_string(&path) {
                if !text.trim().is_empty() {
                    match serde_json::from_str::<Settings>(&text) {
                        Ok(settings) => self.save_settings(&settings)?,
                        Err(error) => warn!("import {}: {error}", path.display()),
                    }
                }
            }
        }

        if self.count("schedules")? == 0 {
            let path = data_dir.join("schedules.json");
            if let Ok(text) = std::fs::read_to_string(&path) {
                if !text.trim().is_empty() {
                    match serde_json::from_str::<Vec<ScheduleRecord>>(&text) {
                        Ok(records) => self.save_schedules(&records)?,
                        Err(error) => warn!("import {}: {error}", path.display()),
                    }
                }
            }
        }

        self.meta_set("legacy_imported", "1")?;
        Ok(())
    }

    fn count(&self, table: &str) -> Result<i64, String> {
        let conn = self.conn.lock().expect("database lock");
        let sql = format!("SELECT COUNT(*) FROM {table}");
        conn.query_row(&sql, [], |row| row.get(0))
            .map_err(|e| format!("count {table}: {e}"))
    }

    fn meta_get(&self, key: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().expect("database lock");
        conn.query_row(
            "SELECT value FROM meta WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("read meta {key}: {e}"))
    }

    fn meta_set(&self, key: &str, value: &str) -> Result<(), String> {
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

fn push_field(fields: &mut Vec<(&'static str, String)>, key: &'static str, value: &Option<String>) {
    if let Some(value) = value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        fields.push((key, value.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpi_ai::types::{UserContent, UserMessage};
    use uuid::Uuid;

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("xgrass-db-{}", Uuid::new_v4()))
    }

    fn sample_messages() -> Vec<AgentMessage> {
        vec![AgentMessage::User(UserMessage::new(
            UserContent::Text("你好".into()),
            42,
        ))]
    }

    #[test]
    fn round_trips_messages_settings_and_schedules() {
        let dir = temp_dir();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        db.save_messages(&sample_messages()).unwrap();
        assert_eq!(db.load_messages().len(), 1);

        let settings = Settings {
            providers: vec![Provider {
                id: "deepseek".into(),
                display_name: "DeepSeek".into(),
                base_url: "https://api.deepseek.com".into(),
                api_key: Some("sk-test".into()),
                models: vec![crate::settings::ProviderModel {
                    id: "deepseek-chat".into(),
                    name: "DeepSeek Chat".into(),
                }],
                builtin: false,
                source: "catalog".into(),
                ..Provider::default()
            }],
            active_provider: Some("deepseek".into()),
            active_model: Some("deepseek-chat".into()),
            theme: Some("dark".into()),
            palette: Some("warm".into()),
            locale: Some("en".into()),
            busy_send: Some("now".into()),
            font_size: Some("16".into()),
            web_search_provider: Some("brave".into()),
            web_search_mode: Some("balanced".into()),
            web_search_api_key: Some("sk-search".into()),
            ..Settings::default()
        };
        db.save_settings(&settings).unwrap();
        let loaded = db.load_settings().unwrap();
        assert_eq!(loaded.active_model.as_deref(), Some("deepseek-chat"));
        assert_eq!(loaded.providers.len(), 1);
        assert_eq!(loaded.providers[0].api_key.as_deref(), Some("sk-test"));
        assert_eq!(loaded.theme.as_deref(), Some("dark"));
        assert_eq!(loaded.palette.as_deref(), Some("warm"));
        assert_eq!(loaded.locale.as_deref(), Some("en"));
        assert_eq!(loaded.busy_send_name(), "now");
        assert_eq!(loaded.font_size_px(), 16);
        assert_eq!(loaded.web_search_provider.as_deref(), Some("brave"));
        assert_eq!(loaded.web_search_mode.as_deref(), Some("balanced"));
        assert_eq!(loaded.web_search_api_key.as_deref(), Some("sk-search"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn imports_legacy_json_once() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("transcript.json"),
            serde_json::to_string(&sample_messages()).unwrap(),
        )
        .unwrap();
        std::fs::write(
            dir.join("settings.json"),
            serde_json::to_string(&Settings {
                model: Some("legacy-model".into()),
                ..Settings::default()
            })
            .unwrap(),
        )
        .unwrap();

        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        db.migrate_legacy(&dir).unwrap();
        assert_eq!(db.load_messages().len(), 1);
        assert_eq!(
            db.load_settings().unwrap().model.as_deref(),
            Some("legacy-model")
        );

        // Clearing a table must not let the old JSON files back in.
        db.save_settings(&Settings::default()).unwrap();
        db.migrate_legacy(&dir).unwrap();
        assert!(db.load_settings().unwrap().model.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
