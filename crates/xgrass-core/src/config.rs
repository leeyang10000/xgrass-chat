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
//!   plans/                        # approved / revised plan markdown
//!   uploads/                      # attachment copies
//! ```

use std::path::{Path, PathBuf};

use tracing::warn;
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
    /// The active model's user-configured context window in tokens, when set.
    pub context_window: Option<u64>,
    /// The active model's last detected context window, when any.
    pub detected_context_window: Option<u64>,
    /// DSH file/shell policy: `read-only`, `workspace-write` or
    /// `danger-full-access`. Defaults to workspace-write.
    pub permission: SandboxMode,
    pub workdir: PathBuf,
    /// SQLite database + agent state. Defaults to `~/.xgrass-chat`.
    pub data_dir: PathBuf,
    /// Optional release-app root override (tests/embedding). Production leaves
    /// this `None`, which resolves to `$XGRASS_HOME/apps` — never
    /// `XGRASS_DATA_DIR`, which may point at a fallback writable directory.
    pub apps_root: Option<PathBuf>,
    pub port: u16,
    /// Web search backend: empty/`off`, `bocha`, `brave`, `deepseek` or
    /// `duckduckgo`. Saved settings always overwrite this.
    pub web_search_provider: String,
    /// `speed` / `balanced` / `quality`.
    pub web_search_mode: String,
    pub web_search_api_key: Option<String>,
    /// Worker-only per-task browser. Off by default.
    pub browser_enabled: bool,
    /// Start Chromium headless (default true).
    pub browser_headless: bool,
    /// Optional system Chrome/Chromium executable.
    pub browser_executable_path: Option<String>,
    /// Worker-only desktop control (CUA). Off by default.
    pub cua_enabled: bool,
    /// Allow real system keyboard/mouse input. Off by default.
    pub cua_allow_system_input: bool,
    /// User-selected context ceiling in K tokens. The effective window is the
    /// smaller of this and the model's window (configured, detected or
    /// catalog, with a 262,144 default).
    pub context_size_k: u32,
    /// Saved proxy, or the process environment's default. `None` = direct.
    pub http_proxy: Option<String>,
    /// `normal` / `always`; absent keeps the default transient retries.
    pub retry_mode: Option<String>,
    /// Embedded Android node root (private `noBackupFilesDir` child). When set,
    /// the process is a mobile node: paths are explicit, no HOME/cwd/env
    /// fallback is allowed and desktop-only capabilities are disabled.
    pub embedded_root: Option<PathBuf>,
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
        // The environment only supplies a default; a saved setting in SQLite
        // replaces it (an explicitly saved empty value means direct).
        let http_proxy = ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"]
            .iter()
            .find_map(|name| {
                std::env::var(name)
                    .ok()
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty())
            });

        Ok(Self {
            provider,
            api_key,
            base_url,
            model,
            thinking: thinking.0,
            thinking_explicit: thinking.1,
            reasoning_efforts: None,
            context_window: None,
            detected_context_window: None,
            permission,
            workdir,
            data_dir,
            apps_root: None,
            port,
            web_search_provider: String::new(),
            web_search_mode: "balanced".into(),
            web_search_api_key: None,
            browser_enabled: false,
            browser_headless: true,
            browser_executable_path: None,
            cua_enabled: false,
            cua_allow_system_input: false,
            context_size_k: 262,
            http_proxy,
            retry_mode: None,
            embedded_root: None,
        })
    }

    /// Explicit embedded node configuration. Never reads HOME, the current
    /// directory or node environment variables for its paths.
    pub fn for_embedded_root(root: impl Into<PathBuf>) -> Result<Self, String> {
        let root = absolute_or_normalized(root.into())?;
        let data_dir = root.join("data");
        let workdir = root.join("workspace");
        let apps_root = root.join("apps");
        std::fs::create_dir_all(&data_dir)
            .map_err(|error| format!("create embedded data dir {}: {error}", data_dir.display()))?;
        std::fs::create_dir_all(&workdir)
            .map_err(|error| format!("create embedded workdir {}: {error}", workdir.display()))?;
        std::fs::create_dir_all(&apps_root).map_err(|error| {
            format!("create embedded apps dir {}: {error}", apps_root.display())
        })?;
        Ok(Self {
            provider: String::new(),
            api_key: None,
            base_url: String::new(),
            model: String::new(),
            thinking: ThinkingLevel::Off,
            thinking_explicit: false,
            reasoning_efforts: None,
            context_window: None,
            detected_context_window: None,
            permission: SandboxMode::WorkspaceWrite,
            workdir,
            data_dir,
            apps_root: Some(apps_root),
            port: 0,
            web_search_provider: String::new(),
            web_search_mode: "balanced".into(),
            web_search_api_key: None,
            browser_enabled: false,
            browser_headless: true,
            browser_executable_path: None,
            cua_enabled: false,
            cua_allow_system_input: false,
            context_size_k: 262,
            http_proxy: None,
            retry_mode: None,
            embedded_root: Some(root),
        })
    }

    pub fn is_mobile(&self) -> bool {
        self.embedded_root.is_some()
    }

    /// Re-apply the mobile capability boundary after loading saved or remote
    /// settings. Embedded nodes never gain desktop-only tools, ptys, browser,
    /// external MCP or full filesystem access.
    pub fn apply_mobile_policy(&mut self) {
        let Some(root) = self.embedded_root.clone() else {
            return;
        };
        let workspace = root.join("workspace");
        let data_dir = root.join("data");
        self.data_dir = data_dir;
        self.workdir = workspace;
        self.apps_root = Some(root.join("apps"));
        if self.permission == SandboxMode::DangerFullAccess {
            self.permission = SandboxMode::WorkspaceWrite;
        }
        self.browser_enabled = false;
        self.browser_executable_path = None;
        self.cua_allow_system_input = false;
        // Mobile control is governed by the phone's time-limited grant, never
        // by the remote desktop switch.
        self.cua_enabled = false;
    }

    pub fn with_data_dir(mut self, data_dir: impl Into<PathBuf>) -> Self {
        self.data_dir = data_dir.into();
        self
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("xgrass.db")
    }

    /// Release app install root. Production resolves `$XGRASS_HOME/apps`
    /// exactly, independent of any `XGRASS_DATA_DIR` fallback.
    pub fn app_release_root(&self) -> Result<PathBuf, String> {
        match &self.apps_root {
            Some(path) => Ok(path.clone()),
            None => Ok(xgrass_home()?.join("apps")),
        }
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

    /// If `data_dir` cannot host SQLite sidecars (Windows os error 5 on
    /// `~\.xgrass-chat` and `%TEMP%` is common here), move to a directory
    /// this process can write and copy `xgrass.db` so settings survive.
    pub fn adopt_writable_data_dir(&mut self) -> Result<(), String> {
        if let Some(root) = &self.embedded_root {
            let root = root.clone();
            let candidates: Vec<(&str, &Path)> = vec![
                ("data", self.data_dir.as_path()),
                ("workdir", self.workdir.as_path()),
                ("root", root.as_path()),
            ];
            for (label, path) in candidates {
                if !dir_is_writable(path) {
                    return Err(format!(
                        "embedded {label} directory is not writable: {}",
                        path.display()
                    ));
                }
            }
            let tmp = root.join("tmp");
            std::fs::create_dir_all(&tmp)
                .map_err(|error| format!("create embedded tmp {}: {error}", tmp.display()))?;
            if !dir_is_writable(&tmp) {
                return Err(format!(
                    "embedded temp directory is not writable: {}",
                    tmp.display()
                ));
            }
            // Embedded processes must not depend on a shared/global temp tree.
            std::env::set_var("TMP", &tmp);
            std::env::set_var("TEMP", &tmp);
            std::env::set_var("TMPDIR", &tmp);
            return Ok(());
        }
        let preferred = self.data_dir.clone();
        let chosen = first_writable_data_dir(&preferred)?;
        if chosen != preferred {
            copy_sqlite_files(&preferred, &chosen);
            warn!(
                from = %preferred.display(),
                to = %chosen.display(),
                "data directory is not writable; using fallback"
            );
            self.data_dir = chosen;
        }
        redirect_process_temp(&self.data_dir);
        Ok(())
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.workdir)?;
        std::fs::create_dir_all(self.uploads_dir())?;
        // Best-effort: the first turn's Session::create also mkdirs this tree.
        // Creating it at startup means a Windows ACL/Defender hiccup is not
        // the first write of a send.
        let _ = std::fs::create_dir_all(self.data_dir.join("sessions"));
        Ok(())
    }

    pub fn thinking_name(&self) -> &'static str {
        thinking_name(self.thinking)
    }
}

fn dir_is_writable(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(
        ".xgrass-write-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    match std::fs::write(&probe, b"ok") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn first_writable_data_dir(preferred: &Path) -> Result<PathBuf, String> {
    let mut tried = vec![preferred.to_path_buf()];
    if dir_is_writable(preferred) {
        return Ok(preferred.to_path_buf());
    }
    let mut candidates = Vec::new();
    if let Some(local) = dirs::data_local_dir() {
        candidates.push(local.join("xgrass-chat"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            candidates.push(parent.join("xgrass-data"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join(".xgrass-chat-data"));
    }
    for dir in candidates {
        if tried.iter().any(|seen| seen == &dir) {
            continue;
        }
        tried.push(dir.clone());
        if dir_is_writable(&dir) {
            return Ok(dir);
        }
    }
    Err(format!(
        "cannot write application data (os error 5). Tried: {}",
        tried
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

fn copy_sqlite_files(from: &Path, to: &Path) {
    let dest_db = to.join("xgrass.db");
    if dest_db.exists() {
        return;
    }
    let _ = std::fs::create_dir_all(to);
    for name in ["xgrass.db", "xgrass.db-wal", "xgrass.db-shm"] {
        let src = from.join(name);
        if !src.is_file() {
            continue;
        }
        if let Err(error) = std::fs::copy(&src, to.join(name)) {
            warn!(from = %src.display(), "could not copy sqlite file: {error}");
        }
    }
}

fn redirect_process_temp(data_dir: &Path) {
    if dir_is_writable(&std::env::temp_dir()) {
        return;
    }
    let tmp = data_dir.join("tmp");
    if !dir_is_writable(&tmp) {
        return;
    }
    std::env::set_var("TMP", &tmp);
    std::env::set_var("TEMP", &tmp);
    std::env::set_var("TMPDIR", &tmp);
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
    let legacy = data_dir.join("agents").join(AGENT_NAME).join("workspace");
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

fn absolute_or_normalized(path: PathBuf) -> Result<PathBuf, String> {
    let absolute = absolute_path(&path)?;
    std::fs::create_dir_all(&absolute)
        .map_err(|e| format!("create directory {}: {e}", absolute.display()))?;
    absolute
        .canonicalize()
        .map_err(|e| format!("resolve directory {}: {e}", absolute.display()))
}

/// Workspace checkout of a bundled resource (`built-in-apps`, `built-in-skills`).
fn workspace_bundled_dir(dir_name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join(dir_name)
}

/// Cargo writes Tauri bundle resources next to the debug/release binary once
/// and does not refresh them when only those files change. Prefer the live
/// workspace tree over any such snapshot.
pub(crate) fn is_cargo_target_output(path: &Path) -> bool {
    let parts: Vec<String> = path
        .iter()
        .map(|component| component.to_string_lossy().into_owned())
        .collect();
    for index in 0..parts.len() {
        if parts[index] != "target" {
            continue;
        }
        let rest = &parts[index + 1..];
        if rest
            .first()
            .is_some_and(|part| matches!(part.as_str(), "debug" | "release"))
        {
            return true;
        }
        if rest.len() >= 2
            && rest[0].contains('-')
            && matches!(rest[1].as_str(), "debug" | "release")
        {
            return true;
        }
    }
    false
}

/// Resolve a bundled resource directory:
/// explicit env → packaged `exe/resources` / macOS `Contents/Resources` →
/// workspace checkout → leftover `exe/<name>` sibling.
///
/// When the workspace tree exists, cargo `target/{debug,release}` snapshots
/// (including an `XGRASS_BUILTIN_*` override that points at one) are ignored
/// so a newer checkout version seeds `$XGRASS_HOME` on the next start.
pub(crate) fn resolve_bundled_dir(env_name: &str, dir_name: &str) -> Option<PathBuf> {
    let workspace = workspace_bundled_dir(dir_name);
    let skip_stale = |candidate: &Path| workspace.is_dir() && is_cargo_target_output(candidate);
    if let Some(value) = std::env::var_os(env_name) {
        if !value.is_empty() {
            let path = PathBuf::from(value);
            if path.is_dir() && !skip_stale(&path) {
                return Some(path);
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let packaged = dir.join("resources").join(dir_name);
            if packaged.is_dir() && !skip_stale(&packaged) {
                return Some(packaged);
            }
            #[cfg(target_os = "macos")]
            {
                let candidate = dir.join("..").join("Resources").join(dir_name);
                if candidate.is_dir() {
                    return Some(candidate);
                }
            }
        }
    }
    if workspace.is_dir() {
        return Some(workspace);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(dir_name);
            if sibling.is_dir() {
                return Some(sibling);
            }
        }
    }
    None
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
            context_window: None,
            detected_context_window: None,
            permission: xgrass_sandbox::SandboxMode::default(),
            workdir,
            data_dir,
            apps_root: None,
            port: 0,
            web_search_provider: String::new(),
            web_search_mode: "balanced".into(),
            web_search_api_key: None,
            browser_enabled: false,
            browser_headless: true,
            browser_executable_path: None,
            cua_enabled: false,
            cua_allow_system_input: false,
            context_size_k: 262,
            http_proxy: None,
            retry_mode: None,
            embedded_root: None,
        }
    }

    #[test]
    fn a_clean_data_dir_uses_the_branded_workspace() {
        let data_dir = temp_dir();
        assert_eq!(default_workdir_for(&data_dir), data_dir.join("workspace"));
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
    fn a_writable_data_dir_is_kept() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/config-tests")
            .join(format!("writable-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut config = config_for(dir.join("workspace"), dir.clone());
        config.adopt_writable_data_dir().unwrap();
        assert_eq!(config.data_dir, dir);
        let _ = std::fs::remove_dir_all(&dir);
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

    #[test]
    fn cargo_target_output_detects_tauri_resource_snapshots() {
        assert!(is_cargo_target_output(Path::new(
            "/repo/target/debug/built-in-apps"
        )));
        assert!(is_cargo_target_output(Path::new(
            "/repo/target/release/built-in-skills"
        )));
        assert!(is_cargo_target_output(Path::new(
            "/repo/target/aarch64-apple-darwin/debug/built-in-apps"
        )));
        assert!(is_cargo_target_output(
            Path::new("C:")
                .join("repo")
                .join("target")
                .join("debug")
                .join("built-in-apps")
                .as_path()
        ));
        assert!(!is_cargo_target_output(Path::new("/repo/built-in-apps")));
        assert!(!is_cargo_target_output(Path::new("/app/built-in-apps")));
        assert!(!is_cargo_target_output(Path::new(
            "/Applications/xgrass-chat.app/Contents/Resources/built-in-apps"
        )));
    }
}
