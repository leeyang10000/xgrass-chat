//! Local desktop preferences (screenshot hotkey, minor UI prefs). Kept separate
//! from the Harness node database so a remote node never changes local hotkeys.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::Manager;

static PREFS_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct DesktopPrefs {
    #[serde(default)]
    screenshot_shortcut: Option<String>,
    #[serde(default)]
    values: BTreeMap<String, String>,
}

fn prefs_path(app: &tauri::AppHandle) -> PathBuf {
    let dir = app
        .path()
        .app_config_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("xgrass-chat"));
    dir.join("desktop-prefs.json")
}

fn load(app: &tauri::AppHandle) -> DesktopPrefs {
    let path = prefs_path(app);
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<DesktopPrefs>(&text).ok())
        .unwrap_or_default()
}

fn save(app: &tauri::AppHandle, prefs: &DesktopPrefs) -> Result<(), String> {
    let path = prefs_path(app);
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
    if let Err(first_error) = std::fs::rename(&temp, &path) {
        let _ = std::fs::remove_file(&path);
        std::fs::rename(&temp, &path).map_err(|error| {
            let _ = std::fs::remove_file(&temp);
            format!("install prefs: {error} (initial: {first_error})")
        })?;
    }
    Ok(())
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
