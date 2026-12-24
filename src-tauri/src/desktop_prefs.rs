//! Local desktop preferences (screenshot hotkey, minor UI prefs). Kept separate
//! from the Harness node database so a remote node never changes local hotkeys.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::Manager;

static PREFS_LOCK: Mutex<()> = Mutex::new(());

const SERVER_URL_PREF_KEY: &str = "server_url";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct DesktopPrefs {
    #[serde(default)]
    screenshot_shortcut: Option<String>,
    #[serde(default)]
    values: BTreeMap<String, String>,
}

/// Strict read result for the login-related `server_url` preference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerUrlPrefRead {
    /// `found` | `unset` | `missing` | `read_error` | `corrupt`
    pub status: &'static str,
    pub value: Option<String>,
    /// Fixed OS error code/kind only (never file contents or paths).
    pub error_code: Option<String>,
}

impl ServerUrlPrefRead {
    fn status(status: &'static str) -> Self {
        Self {
            status,
            value: None,
            error_code: None,
        }
    }

    fn found(value: String) -> Self {
        Self {
            status: "found",
            value: Some(value),
            error_code: None,
        }
    }

    fn read_error(error: &std::io::Error) -> Self {
        let code = error
            .raw_os_error()
            .map(|raw| raw.to_string())
            .unwrap_or_else(|| format!("{:?}", error.kind()));
        Self {
            status: "read_error",
            value: None,
            error_code: Some(code),
        }
    }
}

fn prefs_path(app: &tauri::AppHandle) -> PathBuf {
    let dir = app
        .path()
        .app_config_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("xgrass-chat"));
    dir.join("desktop-prefs.json")
}

fn load_from_path(path: &Path) -> Option<DesktopPrefs> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<DesktopPrefs>(&text).ok())
}

fn load(app: &tauri::AppHandle) -> DesktopPrefs {
    load_from_path(&prefs_path(app)).unwrap_or_default()
}

fn save_to_path(path: &Path, prefs: &DesktopPrefs) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("create prefs dir: {error}"))?;
    }
    let body = serde_json::to_string_pretty(prefs).map_err(|error| error.to_string())?;
    let temp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4().simple()));
    std::fs::write(&temp, body).map_err(|error| format!("write prefs temp: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600));
    }
    if let Err(first_error) = std::fs::rename(&temp, path) {
        let _ = std::fs::remove_file(path);
        std::fs::rename(&temp, path).map_err(|error| {
            let _ = std::fs::remove_file(&temp);
            format!("install prefs: {error} (initial: {first_error})")
        })?;
    }
    Ok(())
}

fn save(app: &tauri::AppHandle, prefs: &DesktopPrefs) -> Result<(), String> {
    save_to_path(&prefs_path(app), prefs)
}

/// Strictly read the login-related `server_url` preference without collapsing
/// missing/unset/read failure/corrupt JSON into one nullable value.
pub fn read_server_url_pref_from_path(path: &Path) -> ServerUrlPrefRead {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return ServerUrlPrefRead::status("missing");
        }
        Err(error) => return ServerUrlPrefRead::read_error(&error),
    };
    let prefs = match serde_json::from_str::<DesktopPrefs>(&text) {
        Ok(prefs) => prefs,
        Err(_) => return ServerUrlPrefRead::status("corrupt"),
    };
    match prefs.values.get(SERVER_URL_PREF_KEY) {
        Some(value) if !value.trim().is_empty() => ServerUrlPrefRead::found(value.clone()),
        _ => ServerUrlPrefRead::status("unset"),
    }
}

pub fn read_server_url_pref(app: &tauri::AppHandle) -> ServerUrlPrefRead {
    let _guard = PREFS_LOCK.lock().ok();
    read_server_url_pref_from_path(&prefs_path(app))
}

pub fn get_pref(app: &tauri::AppHandle, key: &str) -> Option<String> {
    let _guard = PREFS_LOCK.lock().ok();
    load(app).values.get(key).cloned()
}

pub fn set_pref(app: &tauri::AppHandle, key: &str, value: &str) -> Result<(), String> {
    let _guard = PREFS_LOCK.lock().map_err(|_| "prefs lock poisoned")?;
    let mut prefs = load(app);
    prefs.values.insert(key.to_string(), value.to_string());
    save(app, &prefs)
}

pub fn screenshot_shortcut(app: &tauri::AppHandle) -> Option<String> {
    let _guard = PREFS_LOCK.lock().ok();
    load(app).screenshot_shortcut
}

pub fn set_screenshot_shortcut(app: &tauri::AppHandle, shortcut: &str) -> Result<(), String> {
    let _guard = PREFS_LOCK.lock().map_err(|_| "prefs lock poisoned")?;
    let mut prefs = load(app);
    prefs.screenshot_shortcut = Some(shortcut.to_string());
    save(app, &prefs)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempPrefs {
        dir: PathBuf,
        path: PathBuf,
    }

    impl TempPrefs {
        fn new() -> Self {
            let dir =
                std::env::temp_dir().join(format!("xgrass-prefs-test-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).expect("create temp dir");
            let path = dir.join("desktop-prefs.json");
            Self { dir, path }
        }

        fn write(&self, body: &str) {
            std::fs::write(&self.path, body).expect("write prefs");
        }
    }

    impl Drop for TempPrefs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn missing_file_is_distinct_from_unset_key() {
        let temp = TempPrefs::new();
        let missing = read_server_url_pref_from_path(&temp.path);
        assert_eq!(missing.status, "missing");
        assert_eq!(missing.value, None);

        temp.write(r#"{"values":{"locale":"en"}}"#);
        let unset = read_server_url_pref_from_path(&temp.path);
        assert_eq!(unset.status, "unset");
        assert_eq!(unset.value, None);
        assert!(load_from_path(&temp.path).is_some());
    }

    #[test]
    fn found_value_is_returned_without_normalizing() {
        let temp = TempPrefs::new();
        temp.write(r#"{"values":{"server_url":" https://dev.example.com/ "}}"#);
        let found = read_server_url_pref_from_path(&temp.path);
        assert_eq!(found.status, "found");
        assert_eq!(found.value.as_deref(), Some(" https://dev.example.com/ "));
    }

    #[test]
    fn corrupt_json_is_reported_and_lenient_reads_keep_defaults() {
        let temp = TempPrefs::new();
        temp.write("{not json");
        let corrupt = read_server_url_pref_from_path(&temp.path);
        assert_eq!(corrupt.status, "corrupt");
        assert_eq!(corrupt.value, None);
        // Unrelated preference reads keep the existing lenient default behavior.
        assert!(load_from_path(&temp.path).is_none());
    }

    #[test]
    fn read_failure_is_reported_with_system_error_code() {
        let temp = TempPrefs::new();
        // A directory at the file path reliably fails read_to_string on Unix.
        let dir_path = temp.dir.join("desktop-prefs.json");
        std::fs::create_dir_all(&dir_path).expect("create dir at prefs path");
        let failed = read_server_url_pref_from_path(&dir_path);
        assert_eq!(failed.status, "read_error");
        assert!(failed.error_code.is_some());
    }

    #[test]
    fn writing_prefs_round_trips_and_recovers_corrupt_file() {
        let temp = TempPrefs::new();
        temp.write("{broken");
        let mut prefs = load_from_path(&temp.path).unwrap_or_default();
        prefs.values.insert(
            SERVER_URL_PREF_KEY.to_string(),
            "https://dev.example.com".into(),
        );
        save_to_path(&temp.path, &prefs).expect("save prefs");
        let read = read_server_url_pref_from_path(&temp.path);
        assert_eq!(read.status, "found");
        assert_eq!(read.value.as_deref(), Some("https://dev.example.com"));
    }
}
