//! Process configuration, read once from the environment.
//!
//! Application data lives under `~/.xgrass-chat` (or `XGRASS_HOME`), while
//! workdir-local files live under `<workdir>/.xgrass-chat`:
//!
//! ```text
//! ~/.xgrass-chat/
//!   xgrass.db
//!   workspace/                    # default tool cwd
//!
//! <workdir>/.xgrass-chat/
//!   skills/                       # SKILL.md files
//!   mcp.json
//!   uploads/                      # attachment copies
//! ```

use std::path::{Path, PathBuf};

use xgrass_sandbox::SandboxMode;

/// Reasoning effort vocabulary shared with the harness and the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThinkingLevel {
    #[default]
    Off,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl ThinkingLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Minimal => "minimal",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
        }
    }
}

/// Folder name used when `XGRASS_HOME` is not set.
pub const HOME_DIR_NAME: &str = ".xgrass-chat";
/// Hidden folder inside the current workspace holding skills, MCP config and
/// attachment copies.
pub const XGRASS_DIR_NAME: &str = ".xgrass-chat";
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
    /// Whether `thinking` was chosen explicitly. `false` means the model's
    /// implied default applies, and no effort is sent when it has none.
    pub thinking_explicit: bool,
    /// The active model's stored `reasoningEfforts` override, when any.
    pub reasoning_efforts: Option<crate::reasoning::ModelReasoningEfforts>,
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

        let data_dir = match env_path("XGRASS_DATA_DIR") {
            Some(dir) => dir,
            None => home,
        };

        let workdir = match env_path("XGRASS_WORKDIR") {
            Some(path) => normalize_or_create_dir(&path)?,
            None => default_workdir_for(&data_dir),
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
        let thinking = match std::env::var("THINKING")
            .ok()
            .or_else(|| std::env::var("XGRASS_THINKING").ok())
            .and_then(|v| parse_thinking(&v))
        {
            Some(level) => (level, true),
            None => (ThinkingLevel::Off, false),
        };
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
            thinking: thinking.0,
            thinking_explicit: thinking.1,
            reasoning_efforts: None,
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
        self.xgrass_dir().join("uploads")
    }

    /// The hidden folder inside the current workspace. Skills, `mcp.json` and
    /// uploads all live here.
    pub fn xgrass_dir(&self) -> PathBuf {
        self.workdir.join(XGRASS_DIR_NAME)
    }

    /// The default workspace used when settings do not override it.
    pub fn default_workdir(&self) -> PathBuf {
        default_workdir_for(&self.data_dir)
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

/// `data_dir/workspace`, unless only the legacy `agents/main/workspace` tree
/// exists. In that case keep using it so existing sessions keep their files.
fn default_workdir_for(data_dir: &Path) -> PathBuf {
    let workspace = data_dir.join("workspace");
    let legacy = data_dir
        .join("agents")
        .join(AGENT_NAME)
        .join("workspace");
    if !workspace.exists() && legacy.exists() {
        legacy
    } else {
        workspace
    }
}

pub fn thinking_name(level: ThinkingLevel) -> &'static str {
    level.as_str()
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

pub(crate) fn parse_thinking(value: &str) -> Option<ThinkingLevel> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "off" | "none" | "false" | "0" => Some(ThinkingLevel::Off),
        "minimal" | "min" => Some(ThinkingLevel::Minimal),
        "low" => Some(ThinkingLevel::Low),
        "medium" | "med" | "default" | "true" | "1" => Some(ThinkingLevel::Medium),
        "high" => Some(ThinkingLevel::High),
        "xhigh" | "x-high" => Some(ThinkingLevel::Xhigh),
        "max" => Some(ThinkingLevel::Max),
        // Unknown spellings are not a level: the deficit shows as the model's
        // own default, never as a silent Medium.
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("xgrass-config-{}", Uuid::new_v4()))
    }

    fn config_for(workdir: PathBuf, data_dir: PathBuf) -> Config {
        Config {
            provider: "test".into(),
            api_key: None,
            base_url: String::new(),
            model: "test".into(),
            thinking: ThinkingLevel::Off,
            thinking_explicit: false,
            reasoning_efforts: None,
            permission: xgrass_sandbox::SandboxMode::default(),
            workdir,
            data_dir,
            port: 0,
            web_search_provider: String::new(),
            web_search_mode: "balanced".into(),
            web_search_api_key: None,
        }
    }

    #[test]
    fn a_clean_data_dir_uses_the_branded_workspace() {
        let data_dir = temp_dir();
        assert_eq!(
            default_workdir_for(&data_dir),
            data_dir.join("workspace")
        );
    }

    #[test]
    fn an_existing_legacy_workspace_is_kept() {
        let data_dir = temp_dir();
        let legacy = data_dir.join("agents/main/workspace");
        std::fs::create_dir_all(&legacy).unwrap();
        assert_eq!(default_workdir_for(&data_dir), legacy);
        // Once the new workspace exists it wins.
        let workspace = data_dir.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        assert_eq!(default_workdir_for(&data_dir), workspace);
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn workdir_local_files_live_under_the_hidden_folder() {
        let dir = temp_dir();
        let config = config_for(dir.clone(), dir.join("data"));
        assert_eq!(config.xgrass_dir(), dir.join(".xgrass-chat"));
        assert_eq!(config.uploads_dir(), dir.join(".xgrass-chat/uploads"));
        assert!(config.default_workdir().ends_with("workspace"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
