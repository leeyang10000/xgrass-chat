//! Process configuration, read once from the environment.
//!
//! Everything lives under `~/.xgrass-chat` (or `XGRASS_HOME`):
//!
//! ```text
//! ~/.xgrass-chat/
//!   xgrass.db
//!   agents/main/workspace/   # tool cwd
//!   agents/main/uploads/     # attachment copies
//! ```

use std::path::{Path, PathBuf};

use rpi_ai::types::ThinkingLevel;
use xgrass_sandbox::SandboxMode;

/// Folder name used when `XGRASS_HOME` is not set.
pub const HOME_DIR_NAME: &str = ".xgrass-chat";
/// The single conversation always belongs to the `main` agent.
pub const AGENT_NAME: &str = "main";

#[derive(Debug, Clone)]
pub struct Config {
    /// Provider id shown in the composer and sent as the request identity.
    pub provider: String,
    pub api_key: Option<String>,
    pub base_url: String,
    pub model: String,
    pub thinking: ThinkingLevel,
    /// DSH file/shell policy: `read-only`, `workspace-write` or
    /// `danger-full-access`. Defaults to workspace-write.
    pub permission: SandboxMode,
    pub workdir: PathBuf,
    /// SQLite database + agent state. Defaults to `~/.xgrass-chat`.
    pub data_dir: PathBuf,
    pub port: u16,
    /// Web search backend: empty/`off`, `bocha`, `brave`, `deepseek` or
    /// `duckduckgo`. Saved settings always overwrite this.
    pub web_search_provider: String,
    /// `speed` / `balanced` / `quality`.
    pub web_search_mode: String,
    pub web_search_api_key: Option<String>,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let home = xgrass_home()?;
        let workdir = match env_path("XGRASS_WORKDIR") {
            Some(path) => normalize_or_create_dir(&path)?,
            None => home.join("agents").join(AGENT_NAME).join("workspace"),
        };

        let data_dir = match env_path("XGRASS_DATA_DIR") {
            Some(dir) => dir,
            None => home,
        };

        // No route is implied: only an explicit environment variable fills
        // these. Saved providers normally supply them at startup.
        let provider = std::env::var("XGRASS_PROVIDER")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_default();
        let api_key = std::env::var("API_KEY")
            .ok()
            .or_else(|| std::env::var("DEEPSEEK_API_KEY").ok())
            .or_else(|| std::env::var("XGRASS_API_KEY").ok())
            .and_then(|value| crate::settings::sanitize_api_key(&value));
        let base_url = std::env::var("BASE_URL")
            .ok()
            .or_else(|| std::env::var("XGRASS_BASE_URL").ok())
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_default();
        let model = std::env::var("MODEL")
            .ok()
            .or_else(|| std::env::var("XGRASS_MODEL").ok())
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_default();
        let thinking = std::env::var("THINKING")
            .ok()
            .or_else(|| std::env::var("XGRASS_THINKING").ok())
            .map(|v| parse_thinking(&v))
            .unwrap_or(ThinkingLevel::Off);
        let permission = std::env::var("PERMISSION")
            .ok()
            .or_else(|| std::env::var("XGRASS_PERMISSION").ok())
            .map(|v| SandboxMode::parse(&v))
            .unwrap_or_default();
        let port = std::env::var("PORT")
            .ok()
            .or_else(|| std::env::var("XGRASS_PORT").ok())
            .and_then(|v| v.parse().ok())
            .unwrap_or(3000);

        Ok(Self {
            provider,
            api_key,
            base_url,
            model,
            thinking,
            permission,
            workdir,
            data_dir,
            port,
            web_search_provider: String::new(),
            web_search_mode: "balanced".into(),
            web_search_api_key: None,
        })
    }

    pub fn with_data_dir(mut self, data_dir: impl Into<PathBuf>) -> Self {
        self.data_dir = data_dir.into();
        self
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("xgrass.db")
    }

    /// Attachment copies sent with a user message.
    pub fn uploads_dir(&self) -> PathBuf {
        self.data_dir
            .join("agents")
            .join(AGENT_NAME)
            .join("uploads")
    }

    /// The default workspace used when settings do not override it.
    pub fn default_workdir(&self) -> PathBuf {
        self.data_dir
            .join("agents")
            .join(AGENT_NAME)
            .join("workspace")
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.workdir)?;
        std::fs::create_dir_all(self.uploads_dir())
    }

    pub fn thinking_name(&self) -> &'static str {
        thinking_name(self.thinking)
    }
}

/// `XGRASS_HOME`, else `~/.xgrass-chat`.
pub fn xgrass_home() -> Result<PathBuf, String> {
    if let Some(path) = env_path("XGRASS_HOME") {
        return Ok(path);
    }
    dirs::home_dir()
        .map(|home| home.join(HOME_DIR_NAME))
        .ok_or_else(|| "cannot determine the home directory; set XGRASS_HOME".to_string())
}

pub fn thinking_name(level: ThinkingLevel) -> &'static str {
    match level {
        ThinkingLevel::Off => "off",
        ThinkingLevel::Minimal => "minimal",
        ThinkingLevel::Low => "low",
        ThinkingLevel::Medium => "medium",
        ThinkingLevel::High => "high",
        ThinkingLevel::Xhigh => "xhigh",
        ThinkingLevel::Max => "max",
    }
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var(name)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
}

pub(crate) fn normalize_or_create_dir(path: &Path) -> Result<PathBuf, String> {
    let absolute = absolute_path(path)?;
    std::fs::create_dir_all(&absolute)
        .map_err(|e| format!("create directory {}: {e}", absolute.display()))?;
    Ok(absolute)
}

fn absolute_path(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    std::env::current_dir()
        .map(|cwd| cwd.join(path))
        .map_err(|e| e.to_string())
}

pub(crate) fn parse_thinking(value: &str) -> ThinkingLevel {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "off" | "none" | "false" | "0" => ThinkingLevel::Off,
        "minimal" | "min" => ThinkingLevel::Minimal,
        "low" => ThinkingLevel::Low,
        "medium" | "med" | "default" | "true" | "1" => ThinkingLevel::Medium,
        "high" => ThinkingLevel::High,
        "xhigh" | "x-high" => ThinkingLevel::Xhigh,
        "max" => ThinkingLevel::Max,
        _ => ThinkingLevel::Medium,
    }
}
