// The desktop shell is a GUI app in both debug and release builds: never open
// the Windows console window.
#![windows_subsystem = "windows"]

use std::sync::Arc;

use base64::Engine as _;
use serde_json::Value;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_notification::NotificationExt;
use tokio::sync::broadcast;
use xgrass_core::{
    AttachmentInput, ChatService, Config, McpServerInput, ProviderInput, QuestionAnswer, Settings,
    WorkerModel, WorkspaceMention,
};

mod screenshot;

struct AppState {
    service: Arc<ChatService>,
    data_dir: std::path::PathBuf,
    /// Keep the Tauri tray handle for the whole process lifetime. Tauri's
    /// resource table holds a clone too, but an explicit slot documents the
    /// lifetime and survives manager bookkeeping mistakes.
    tray: std::sync::Mutex<Option<tauri::tray::TrayIcon>>,
}

/// Append one tray diagnostic line. The GUI subsystem swallows stderr, so a
/// tray failure has to leave a file behind to be diagnosable. Logging must not
/// depend on `AppState`: startup failures happen before it is managed, so also
/// write next to the executable (`target/debug/tray.log` in a debug build).
fn write_tray_log(extra_dir: Option<&std::path::Path>, message: &str) {
    use std::io::Write as _;

    let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    let line = format!("{stamp} {message}");

    let mut paths = Vec::new();
    if let Some(dir) = extra_dir {
        paths.push(dir.join("tray.log"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let path = dir.join("tray.log");
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }

    let mut wrote = false;
    for path in &paths {
        let result = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut file| writeln!(file, "{line}"));
        match result {
            Ok(()) => wrote = true,
            Err(error) => eprintln!("tray: {line} (log {}: {error})", path.display()),
        }
    }
    if !wrote {
        eprintln!("tray: {line}");
    }
}

fn tray_log(app: &tauri::AppHandle, message: &str) {
    let extra = app
        .try_state::<AppState>()
        .map(|state| state.data_dir.clone());
    write_tray_log(extra.as_deref(), message);
}

#[tauri::command]
async fn chat_send(
    state: State<'_, AppState>,
    text: String,
    attachments: Option<Vec<AttachmentInput>>,
    mentions: Option<Vec<WorkspaceMention>>,
    now: Option<bool>,
    plan: Option<bool>,
) -> Result<(), String> {
    let attachments = attachments.unwrap_or_default();
    let mentions = mentions.unwrap_or_default();
    let plan = plan.unwrap_or(false);
    if now.unwrap_or(false) {
        state
            .service
            .send_user_message_now(text, attachments, mentions, plan)
            .await
    } else {
        state
            .service
            .send_user_message(text, attachments, mentions, plan)
    }
}

/// Read one OS-dropped file path for the webview's HTML5 attachment flow.
/// Names and bytes travel as base64 so the frontend can rebuild a `File`.
#[tauri::command]
fn chat_read_file(path: String) -> Result<Value, String> {
    const MAX_BYTES: u64 = 50 * 1024 * 1024;
    let path = std::path::PathBuf::from(path);
    let metadata = std::fs::metadata(&path).map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("Dropped path is not a file".to_string());
    }
    if metadata.len() > MAX_BYTES {
        return Err("File is larger than 50 MB".to_string());
    }
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("attachment")
        .to_string();
    let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(serde_json::json!({ "name": name, "data": data }))
}

/// Read one attachment for the preview overlay when the asset protocol cannot
/// serve it. The same `attachment_path` check as the web shell rejects paths
/// outside uploads and the workspace.
#[tauri::command]
fn chat_preview_bytes(state: State<'_, AppState>, path: String) -> Result<String, String> {
    const MAX_BYTES: u64 = 64 * 1024 * 1024;
    let path = state.service.attachment_path(&path)?;
    let metadata = std::fs::metadata(&path).map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("Attachment is not a file".to_string());
    }
    if metadata.len() > MAX_BYTES {
        return Err("Attachment is larger than 64 MB".to_string());
    }
    let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

#[tauri::command]
fn chat_steer(
    state: State<'_, AppState>,
    text: String,
    attachments: Option<Vec<AttachmentInput>>,
    mentions: Option<Vec<WorkspaceMention>>,
    plan: Option<bool>,
) -> Result<(), String> {
    state.service.steer_user_message(
        text,
        attachments.unwrap_or_default(),
        mentions.unwrap_or_default(),
        plan.unwrap_or(false),
    )
}

#[tauri::command]
fn chat_abort(state: State<'_, AppState>) {
    state.service.abort();
}

#[tauri::command]
async fn chat_compact(state: State<'_, AppState>) -> Result<Value, String> {
    state.service.compact_now().await
}

#[tauri::command]
fn chat_answer_approval(
    state: State<'_, AppState>,
    request_id: String,
    allowed: bool,
    always: Option<bool>,
) -> Result<(), String> {
    state
        .service
        .answer_approval(&request_id, allowed, always.unwrap_or(false))
}

#[tauri::command]
fn chat_answer_question(
    state: State<'_, AppState>,
    request_id: String,
    answers: Vec<QuestionAnswer>,
) -> Result<(), String> {
    state.service.answer_question(&request_id, answers)
}

#[tauri::command]
fn chat_cancel_question(state: State<'_, AppState>, request_id: String) -> Result<(), String> {
    state.service.cancel_question(&request_id)
}

#[tauri::command]
fn chat_set_mode(state: State<'_, AppState>, active: bool) -> Value {
    state.service.set_mode(active)
}

#[tauri::command]
fn chat_answer_plan_review(
    state: State<'_, AppState>,
    request_id: String,
    approved: bool,
    feedback: Option<String>,
) -> Result<(), String> {
    state
        .service
        .answer_plan_review(&request_id, approved, feedback)
}

#[tauri::command]
async fn chat_workspace_entries(
    state: State<'_, AppState>,
    query: Option<String>,
    limit: Option<usize>,
) -> Result<Value, String> {
    state
        .service
        .workspace_entries(query.unwrap_or_default(), limit.unwrap_or(50))
        .await
}

#[tauri::command]
fn chat_history(state: State<'_, AppState>) -> Value {
    state.service.history()
}

#[tauri::command]
fn chat_history_older(state: State<'_, AppState>, before_seq: u64) -> Value {
    state.service.history_older(before_seq)
}

#[tauri::command]
fn chat_task_preview(state: State<'_, AppState>, task_id: i64) -> Result<Value, String> {
    state.service.task_preview(task_id)
}

#[tauri::command]
fn chat_kb_page(state: State<'_, AppState>, doc_id: String, page: u32) -> Result<Value, String> {
    state.service.kb_page(&doc_id, page)
}

#[tauri::command]
fn chat_meta(state: State<'_, AppState>) -> Value {
    state.service.meta()
}

#[tauri::command]
fn chat_schedules(state: State<'_, AppState>) -> Value {
    serde_json::json!({ "schedules": state.service.schedules() })
}

#[tauri::command]
fn chat_settings(state: State<'_, AppState>) -> Value {
    state.service.settings()
}

#[tauri::command]
fn chat_check_cua(state: State<'_, AppState>) -> Value {
    state.service.check_cua()
}

#[tauri::command]
fn chat_revoke_cua(state: State<'_, AppState>) -> Value {
    state.service.revoke_cua()
}

#[tauri::command]
async fn chat_clear_browser_profile(state: State<'_, AppState>) -> Result<Value, String> {
    state.service.clear_browser_profile().await
}

/// Let `convertFileSrc` read previews from the active workspace and its
/// uploads. Without this the asset protocol only allows `$HOME`, so a `D:\`
/// workspace returns 403 in the webview.
fn allow_asset_root(app: &tauri::AppHandle, workdir: &str) {
    let scope = app.asset_protocol_scope();
    let root = std::path::Path::new(workdir);
    if let Err(error) = scope.allow_directory(root, true) {
        eprintln!("asset scope for {}: {error}", root.display());
    }
    let uploads = root
        .join(xgrass_core::config::XGRASS_DIR_NAME)
        .join("uploads");
    if let Err(error) = scope.allow_directory(&uploads, true) {
        eprintln!("asset scope for {}: {error}", uploads.display());
    }
}

#[tauri::command]
async fn chat_apply_settings(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    settings: Settings,
) -> Result<Value, String> {
    let view = state.service.apply_settings(settings).await?;
    if let Some(workdir) = view.get("workdir").and_then(Value::as_str) {
        allow_asset_root(&app, workdir);
    }
    Ok(view)
}

#[tauri::command]
fn chat_providers(state: State<'_, AppState>) -> Value {
    state.service.providers()
}

#[tauri::command]
fn chat_env_status(state: State<'_, AppState>, names: Vec<String>) -> Value {
    state.service.env_status(names)
}

#[tauri::command]
async fn chat_list_remote_models(
    state: State<'_, AppState>,
    base_url: Option<String>,
    api_key: Option<String>,
    provider_id: Option<String>,
) -> Result<Value, String> {
    state
        .service
        .list_remote_models(
            base_url.as_deref().unwrap_or_default(),
            api_key,
            provider_id,
        )
        .await
}

#[tauri::command]
async fn chat_save_provider(
    state: State<'_, AppState>,
    provider: ProviderInput,
) -> Result<Value, String> {
    state.service.save_provider(provider).await
}

#[tauri::command]
async fn chat_delete_provider(state: State<'_, AppState>, id: String) -> Result<Value, String> {
    state.service.delete_provider(&id).await
}

#[tauri::command]
async fn chat_select_model(
    state: State<'_, AppState>,
    provider: String,
    model: String,
) -> Result<Value, String> {
    state.service.select_model(&provider, &model).await
}

#[tauri::command]
fn chat_set_worker_models(
    state: State<'_, AppState>,
    models: Vec<WorkerModel>,
) -> Result<Value, String> {
    state.service.set_worker_models(models)
}

#[tauri::command]
async fn chat_interrupt_subagent(
    state: State<'_, AppState>,
    sub_agent_id: i64,
) -> Result<Value, String> {
    state.service.interrupt_subagent(sub_agent_id).await
}

#[tauri::command]
async fn chat_save_mcp(
    state: State<'_, AppState>,
    server: McpServerInput,
) -> Result<Value, String> {
    state.service.save_mcp(server).await
}

#[tauri::command]
async fn chat_toggle_mcp(
    state: State<'_, AppState>,
    name: String,
    enabled: bool,
) -> Result<Value, String> {
    state.service.toggle_mcp(&name, enabled).await
}

#[tauri::command]
async fn chat_delete_mcp(state: State<'_, AppState>, name: String) -> Result<Value, String> {
    state.service.delete_mcp(&name).await
}

#[tauri::command]
async fn chat_create_skill(state: State<'_, AppState>, name: String) -> Result<Value, String> {
    state.service.create_skill(&name).await
}

#[tauri::command]
async fn chat_toggle_skill(
    state: State<'_, AppState>,
    name: String,
    disabled: bool,
) -> Result<Value, String> {
    state.service.toggle_skill(&name, disabled).await
}

#[tauri::command]
fn chat_open_skills_dir(state: State<'_, AppState>) -> Result<Value, String> {
    state.service.open_skills_dir()
}

/// Open a citation or body link in the system browser.
#[tauri::command]
fn chat_open_url(state: State<'_, AppState>, url: String) -> Result<Value, String> {
    state.service.open_url(&url)
}

/// Open a workspace or uploads file with the OS default handler.
#[tauri::command]
fn chat_open_path(state: State<'_, AppState>, path: String) -> Result<Value, String> {
    state.service.open_path(&path)
}

/// Reveal a workspace or uploads file in the platform file manager.
#[tauri::command]
fn chat_reveal_path(state: State<'_, AppState>, path: String) -> Result<Value, String> {
    state.service.reveal_path(&path)
}

#[tauri::command]
fn chat_appearance(
    state: State<'_, AppState>,
    theme: Option<String>,
    palette: Option<String>,
    locale: Option<String>,
    busy_send: Option<String>,
    after_dispatch: Option<String>,
    on_crash_tasks: Option<String>,
    on_interrupt: Option<String>,
    font_size: Option<u32>,
    transcript_view: Option<String>,
    collapse_timing: Option<String>,
    folded_replies: Option<String>,
    image_read: Option<String>,
    screenshot_shortcut: Option<String>,
    multi_task: Option<String>,
    app_split_ratio: Option<f64>,
) -> Result<Value, String> {
    state.service.save_appearance(
        theme,
        palette,
        locale,
        busy_send,
        after_dispatch,
        on_crash_tasks,
        on_interrupt,
        font_size,
        transcript_view,
        collapse_timing,
        folded_replies,
        image_read,
        screenshot_shortcut,
        multi_task,
        app_split_ratio,
    )
}

fn app_value<T: serde::Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

#[tauri::command]
fn apps_list(state: State<'_, AppState>) -> Value {
    app_value(&state.service.apps_list()).unwrap_or_else(|_| {
        serde_json::json!({
            "apps": [],
            "diagnostics": [],
        })
    })
}

#[tauri::command]
fn apps_get(state: State<'_, AppState>, key: String) -> Result<Value, String> {
    app_value(&state.service.apps_get(&key)?)
}

#[tauri::command]
async fn apps_start(state: State<'_, AppState>, key: String) -> Result<Value, String> {
    app_value(&state.service.apps_start(&key).await?)
}

#[tauri::command]
async fn apps_stop(state: State<'_, AppState>, key: String) -> Result<Value, String> {
    app_value(&state.service.apps_stop(&key).await?)
}

#[tauri::command]
async fn apps_open(state: State<'_, AppState>, key: String) -> Result<Value, String> {
    app_value(&state.service.apps_open(&key).await?)
}

#[tauri::command]
fn apps_close(state: State<'_, AppState>, key: String) -> Result<(), String> {
    state.service.apps_close(&key)
}

#[tauri::command]
async fn apps_install_zip(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    task_id: Option<i64>,
    zip_path: Option<String>,
    data: Option<String>,
) -> Result<Value, String> {
    let summary = if let Some(data) = data.filter(|value| !value.is_empty()) {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|error| format!("invalid zip data: {error}"))?;
        state.service.apps_install_zip(&bytes, task_id).await?
    } else {
        let path = match zip_path.filter(|path| !path.trim().is_empty()) {
            Some(path) => std::path::PathBuf::from(path),
            None => {
                let (tx, rx) = tokio::sync::oneshot::channel();
                let mut dialog = app
                    .dialog()
                    .file()
                    .set_title("Install App Package")
                    .add_filter("Xgrass App Package", &["zip"]);
                if let Some(window) = app.get_webview_window("main") {
                    dialog = dialog.set_parent(&window);
                }
                dialog.pick_file(move |path| {
                    let _ = tx.send(path);
                });
                let picked = rx.await.map_err(|_| "file dialog closed".to_string())?;
                let Some(picked) = picked else {
                    return Err("cancelled".into());
                };
                picked.into_path().map_err(|error| error.to_string())?
            }
        };
        state
            .service
            .apps_install_zip_path(&path.to_string_lossy(), task_id)
            .await?
    };
    app_value(&summary)
}

#[tauri::command]
async fn apps_export_zip(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    key: String,
    destination: Option<String>,
) -> Result<Value, String> {
    let path = match destination.filter(|path| !path.trim().is_empty()) {
        Some(path) => std::path::PathBuf::from(path),
        None => {
            let (file_name, _) = state.service.apps_export_zip_bytes(&key)?;
            let (tx, rx) = tokio::sync::oneshot::channel();
            let mut dialog = app
                .dialog()
                .file()
                .set_title("Export App Package")
                .add_filter("Xgrass App Package", &["zip"])
                .set_file_name(&file_name);
            if let Some(window) = app.get_webview_window("main") {
                dialog = dialog.set_parent(&window);
            }
            dialog.save_file(move |path| {
                let _ = tx.send(path);
            });
            let picked = rx.await.map_err(|_| "file dialog closed".to_string())?;
            let Some(picked) = picked else {
                return Err("cancelled".into());
            };
            picked.into_path().map_err(|error| error.to_string())?
        }
    };
    let result = state
        .service
        .apps_export_zip(&key, &path.to_string_lossy())?;
    app_value(&result)
}

#[tauri::command]
async fn apps_uninstall(
    state: State<'_, AppState>,
    key: String,
    purge_data: Option<bool>,
) -> Result<Value, String> {
    app_value(
        &state
            .service
            .apps_uninstall(&key, purge_data.unwrap_or(false))
            .await?,
    )
}

#[tauri::command]
fn apps_send_message(
    state: State<'_, AppState>,
    key: String,
    text: String,
    markdown: Option<String>,
    metadata: Option<Value>,
) -> Result<Value, String> {
    app_value(
        &state
            .service
            .apps_send_message(&key, text, markdown, metadata)?,
    )
}

/// Whether the app is registered to launch when the user logs in.
#[tauri::command]
fn chat_autostart_enabled(app: tauri::AppHandle) -> bool {
    use tauri_plugin_autostart::ManagerExt as _;
    app.autolaunch().is_enabled().unwrap_or(false)
}

/// Toggle the OS login item and return the state the OS reports afterwards.
#[tauri::command]
fn chat_set_autostart(app: tauri::AppHandle, enabled: bool) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt as _;
    let manager = app.autolaunch();
    if enabled {
        manager.enable()
    } else {
        manager.disable()
    }
    .map_err(|error| error.to_string())?;
    manager.is_enabled().map_err(|error| error.to_string())
}

/// Corner radius DWM applies to a rounded Windows window.
#[cfg(windows)]
const WINDOWS_CHROME_RADIUS: f64 = 8.0;

/// Ask DWM to round this window's corners and report the radius it uses so the
/// CSS chrome can mirror it. Windows 10 does not know the attribute, returns
/// E_INVALIDARG, and keeps its native square corners, so the radius is 0 there.
#[cfg(windows)]
fn chrome_corner_radius(window: &tauri::WebviewWindow) -> f64 {
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };

    let Ok(hwnd) = window.hwnd() else { return 0.0 };

    let corner_preference = DWMWCP_ROUND;
    let rounded = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner_preference as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&corner_preference) as u32,
        )
    };

    if rounded.is_ok() {
        WINDOWS_CHROME_RADIUS
    } else {
        0.0
    }
}

/// Style the borderless window so it blends with native chrome: four rounded
/// corners, no system border, and the native drop shadow.
#[cfg(windows)]
fn style_window(window: &tauri::WebviewWindow) {
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
    };

    // Rounds the four corners and returns the radius the UI mirrors in CSS.
    let _ = chrome_corner_radius(window);

    let Ok(hwnd) = window.hwnd() else { return };

    unsafe {
        // Hide the thin DWM frame Windows draws around borderless windows.
        // DWMWA_COLOR_NONE is another Windows 11-only attribute, so this is a
        // no-op on older releases.
        let border_color = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border_color as *const u32 as *const core::ffi::c_void,
            std::mem::size_of_val(&border_color) as u32,
        );
    }
}

/// Corner radii AppKit uses for a plain window on each macOS generation.
#[cfg(target_os = "macos")]
const MACOS_RADIUS_BIG_SUR: f64 = 10.0;
#[cfg(target_os = "macos")]
const MACOS_RADIUS_TAHOE: f64 = 16.0;
#[cfg(target_os = "macos")]
const MACOS_RADIUS_GOLDEN_GATE: f64 = 20.0;

/// Match the corner radius each macOS release uses for its own windows:
/// 10 pt on macOS 11 through 15, 16 pt on macOS 26 Tahoe (toolbar windows use
/// 26 pt, but the app's plain content window matches 16 pt), and 20 pt from
/// macOS 27 Golden Gate onward.
#[cfg(target_os = "macos")]
fn chrome_corner_radius(_window: &tauri::WebviewWindow) -> f64 {
    use objc2_foundation::NSProcessInfo;

    let major = NSProcessInfo::processInfo()
        .operatingSystemVersion()
        .majorVersion;
    match major {
        27.. => MACOS_RADIUS_GOLDEN_GATE,
        26 => MACOS_RADIUS_TAHOE,
        11..=25 => MACOS_RADIUS_BIG_SUR,
        // Borderless windows were square before Big Sur.
        _ => 0.0,
    }
}

/// Clip the content view to the same radius the OS draws so the rounded shape
/// stays crisp and anti-aliased over the desktop.
#[cfg(target_os = "macos")]
fn style_window(window: &tauri::WebviewWindow) {
    use objc2_app_kit::{NSColor, NSWindow};
    use objc2_quartz_core::kCACornerCurveContinuous;

    let radius = chrome_corner_radius(window);
    if radius <= 0.0 {
        return;
    }

    let Ok(ptr) = window.ns_window() else { return };
    // SAFETY: Tauri returns the live NSWindow owned by this webview and setup
    // runs on the main thread, which NSWindow requires.
    let ns_window: &NSWindow = unsafe { &*ptr.cast::<NSWindow>() };

    // Let the desktop show through the rounded corners while keeping the
    // native window shadow.
    ns_window.setOpaque(false);
    ns_window.setBackgroundColor(Some(&NSColor::clearColor()));
    ns_window.setHasShadow(true);

    if let Some(view) = ns_window.contentView() {
        view.setWantsLayer(true);
        if let Some(layer) = view.layer() {
            layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
            layer.setCornerRadius(radius);
            layer.setMasksToBounds(true);
        }
    }

    ns_window.invalidateShadow();
}

#[cfg(not(any(windows, target_os = "macos")))]
fn chrome_corner_radius(_window: &tauri::WebviewWindow) -> f64 {
    // style_window is a no-op here, so the window stays square.
    0.0
}

#[cfg(not(any(windows, target_os = "macos")))]
fn style_window(_window: &tauri::WebviewWindow) {}

/// Native window chrome metrics the UI mirrors with CSS.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct WindowChrome {
    /// Corner radius the OS draws, in CSS pixels.
    radius: f64,
    /// Whether maximizing drops the native rounded corners (Windows).
    square_when_maximized: bool,
}

#[tauri::command]
fn window_chrome(window: tauri::WebviewWindow) -> WindowChrome {
    WindowChrome {
        radius: chrome_corner_radius(&window),
        square_when_maximized: cfg!(windows),
    }
}

/// Switch the macOS app back to a regular activation policy so the Dock icon
/// returns with the window. No-op on other platforms.
#[cfg(target_os = "macos")]
fn restore_dock(app: &tauri::AppHandle) {
    if let Err(error) = app.set_activation_policy(tauri::ActivationPolicy::Regular) {
        tray_log(
            app,
            &format!("set Regular activation policy failed: {error}"),
        );
    }
}

#[cfg(not(target_os = "macos"))]
fn restore_dock(_app: &tauri::AppHandle) {}

/// Drop the macOS Dock icon once the main window is hidden, leaving only the
/// menu bar tray (Accessory policy). No-op on other platforms.
#[cfg(target_os = "macos")]
fn hide_dock(app: &tauri::AppHandle) {
    if let Err(error) = app.set_activation_policy(tauri::ActivationPolicy::Accessory) {
        tray_log(
            app,
            &format!("set Accessory activation policy failed: {error}"),
        );
    }
}

#[cfg(not(target_os = "macos"))]
fn hide_dock(_app: &tauri::AppHandle) {}

/// Rounds that finished while the window was out of sight. Shown as a Dock
/// badge and a number beside the menu bar tray icon (macOS), and in the tray
/// tooltip everywhere; cleared once the window is back in front.
static UNREAD_DONE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn set_unread(app: &tauri::AppHandle, count: u32) {
    UNREAD_DONE.store(count, std::sync::atomic::Ordering::SeqCst);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_badge_count(if count == 0 { None } else { Some(count as i64) });
    }
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(slot) = state.tray.lock() {
            if let Some(tray) = slot.as_ref() {
                #[cfg(target_os = "macos")]
                {
                    let title = if count == 0 {
                        None
                    } else {
                        Some(count.to_string())
                    };
                    let _ = tray.set_title(title);
                }
                let tooltip = if count == 0 {
                    "Xgrass Chat".to_string()
                } else {
                    format!("Xgrass Chat ({count})")
                };
                let _ = tray.set_tooltip(Some(tooltip));
            }
        }
    }
}

fn clear_unread(app: &tauri::AppHandle) {
    if UNREAD_DONE.load(std::sync::atomic::Ordering::SeqCst) != 0 {
        set_unread(app, 0);
    }
}

fn show_main_window(app: &tauri::AppHandle) {
    restore_dock(app);
    clear_unread(app);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Windows fallback that registers a notification-area icon directly on the
/// main window HWND. `tray-icon` (and therefore `TrayIconBuilder`) creates its
/// own hidden window and can fail `Shell_NotifyIconW(NIM_ADD)` without
/// surfacing an error, which left the app with no tray icon at all.
#[cfg(windows)]
mod windows_tray {
    use std::sync::{Mutex, OnceLock};

    use tauri::Manager;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        GetLastError, SetLastError, HWND, LPARAM, LRESULT, POINT, WIN32_ERROR, WPARAM,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW, NIF_ICON,
        NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION, NIN_SELECT, NOTIFYICONDATAW,
        NOTIFYICONDATAW_0, NOTIFYICON_VERSION_4,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
        DestroyIcon, DestroyMenu, DestroyWindow, GetCursorPos, PostMessageW, RegisterClassExW,
        SetForegroundWindow, TrackPopupMenu, CS_HREDRAW, CS_VREDRAW, HICON, HWND_MESSAGE,
        LR_DEFAULTCOLOR, MF_SEPARATOR, MF_STRING, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_NONOTIFY,
        TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK,
        WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
    };

    const TRAY_ID: u32 = 0x5847;
    const TRAY_MESSAGE: u32 = WM_APP + 0x5847;
    const SUBCLASS_ID: usize = 0x5848;
    const HOST_CLASS: &str = "XgrassTrayHost\0";

    /// Handle values are stored as `usize` so the static state is `Send`; the
    /// real handles are only touched on the main (UI) thread.
    struct NativeTray {
        hwnd: usize,
        icon: usize,
        id: u32,
        host_owned: bool,
        subclassed: bool,
    }

    static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
    static CURRENT: Mutex<Option<NativeTray>> = Mutex::new(None);

    pub fn is_installed() -> bool {
        CURRENT.lock().map(|state| state.is_some()).unwrap_or(false)
    }

    fn icon_from_resource(bytes: &[u8], width: i32, height: i32) -> Option<HICON> {
        unsafe {
            CreateIconFromResourceEx(bytes, true, 0x0003_0000, width, height, LR_DEFAULTCOLOR)
        }
        .ok()
    }

    /// Parse the embedded ICO container and turn its 32x32 PNG entry into an
    /// `HICON`. Loading from a file would depend on a writable directory.
    fn icon_from_ico(bytes: &[u8]) -> Option<HICON> {
        if bytes.len() < 6
            || u16::from_le_bytes([bytes[0], bytes[1]]) != 0
            || u16::from_le_bytes([bytes[2], bytes[3]]) != 1
        {
            return None;
        }
        let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        let mut best: Option<(i32, usize, usize)> = None;
        for index in 0..count {
            let entry = 6 + index * 16;
            if entry + 16 > bytes.len() {
                break;
            }
            let width = bytes[entry] as i32;
            let height = bytes[entry + 1] as i32;
            let size = u32::from_le_bytes([
                bytes[entry + 8],
                bytes[entry + 9],
                bytes[entry + 10],
                bytes[entry + 11],
            ]) as usize;
            let offset = u32::from_le_bytes([
                bytes[entry + 12],
                bytes[entry + 13],
                bytes[entry + 14],
                bytes[entry + 15],
            ]) as usize;
            if size == 0 || offset + size > bytes.len() {
                continue;
            }
            let distance = (width - 32).abs() + (height - 32).abs();
            if best
                .map(|(current, _, _)| distance < current)
                .unwrap_or(true)
            {
                best = Some((distance, offset, size));
            }
        }
        let (_, offset, size) = best?;
        icon_from_resource(&bytes[offset..offset + size], 32, 32)
    }

    fn load_icon() -> Result<HICON, String> {
        icon_from_ico(include_bytes!("../icons/tray.ico"))
            .or_else(|| icon_from_resource(include_bytes!("../icons/tray.png"), 32, 32))
            .ok_or_else(|| "could not build an HICON from tray.ico / tray.png".to_string())
    }

    fn handle_tray_event(hwnd: HWND, event: u32) -> bool {
        match event {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK | NIN_SELECT => {
                if let Some(app) = APP.get() {
                    super::show_main_window(app);
                }
                true
            }
            WM_RBUTTONUP | WM_CONTEXTMENU => {
                unsafe { open_menu(hwnd) };
                true
            }
            _ => false,
        }
    }

    unsafe extern "system" fn tray_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _subclass_id: usize,
        _ref_data: usize,
    ) -> LRESULT {
        if message == TRAY_MESSAGE {
            let event = (lparam.0 as u32) & 0xFFFF;
            if handle_tray_event(hwnd, event) {
                return LRESULT(0);
            }
        }
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }

    unsafe extern "system" fn host_wnd_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == TRAY_MESSAGE {
            let event = (lparam.0 as u32) & 0xFFFF;
            if handle_tray_event(hwnd, event) {
                return LRESULT(0);
            }
        }
        if message == WM_DESTROY {
            return LRESULT(0);
        }
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    unsafe fn open_menu(hwnd: HWND) {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let show_label: Vec<u16> = "显示 Xgrass\0".encode_utf16().collect();
        let capture_label: Vec<u16> = "截图\0".encode_utf16().collect();
        let quit_label: Vec<u16> = "退出\0".encode_utf16().collect();
        let _ = AppendMenuW(menu, MF_STRING, 1, PCWSTR(show_label.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, 3, PCWSTR(capture_label.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, 2, PCWSTR(quit_label.as_ptr()));

        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        let _ = SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            point.x,
            point.y,
            None,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);

        match command.0 as u32 {
            1 => {
                if let Some(app) = APP.get() {
                    super::show_main_window(app);
                }
            }
            2 => {
                if let Some(app) = APP.get() {
                    app.exit(0);
                }
            }
            3 => {
                if let Some(app) = APP.get() {
                    super::screenshot::start(app);
                }
            }
            _ => {}
        }
        // Required so a second click dismisses the popup menu cleanly.
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
    }

    fn create_host_window() -> Result<HWND, String> {
        let class: Vec<u16> = HOST_CLASS.encode_utf16().collect();
        let instance = unsafe { GetModuleHandleW(None) }.map_err(|error| error.to_string())?;
        let wnd = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(host_wnd_proc),
            hInstance: instance.into(),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        // Already-registered is fine on Ready retries.
        let _ = unsafe { RegisterClassExW(&wnd) };
        unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                PCWSTR(class.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(instance.into()),
                None,
            )
        }
        .map_err(|error| format!("CreateWindowExW(tray host): {error}"))
    }

    fn notify_add(hwnd: HWND, icon: HICON) -> Result<(), String> {
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY_MESSAGE,
            hIcon: icon,
            ..Default::default()
        };
        for (slot, value) in data.szTip.iter_mut().zip("Xgrass Chat".encode_utf16()) {
            *slot = value;
        }
        unsafe {
            SetLastError(WIN32_ERROR(0));
            if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
                let code = GetLastError().0;
                return Err(notify_error(code));
            }
            let version = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: TRAY_ID,
                Anonymous: NOTIFYICONDATAW_0 {
                    uVersion: NOTIFYICON_VERSION_4,
                },
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &version);
        }
        Ok(())
    }

    fn notify_error(code: u32) -> String {
        let hint = if code == 5 {
            " (ERROR_ACCESS_DENIED: Explorer rejects Shell_NotifyIcon from a lower-integrity \
             process. The workspace sandbox labels the project Low so sandboxed tools can \
             write; the host exe under target/ must not inherit that label.)"
        } else {
            ""
        };
        format!("Shell_NotifyIconW(NIM_ADD) failed: Win32 {code}{hint}")
    }

    pub fn install(app: &tauri::AppHandle) -> Result<(), String> {
        let _ = APP.set(app.clone());
        if is_installed() {
            return Ok(());
        }

        let icon = load_icon()?;
        let window = app
            .get_webview_window("main")
            .ok_or_else(|| "main window is not available".to_string())?;
        let main_hwnd = window.hwnd().map_err(|error| error.to_string())?;

        let mut subclassed = false;
        unsafe {
            if SetWindowSubclass(main_hwnd, Some(tray_proc), SUBCLASS_ID, 0).as_bool() {
                subclassed = true;
            }
        }

        match notify_add(main_hwnd, icon) {
            Ok(()) => {
                if let Ok(mut current) = CURRENT.lock() {
                    *current = Some(NativeTray {
                        hwnd: main_hwnd.0 as usize,
                        icon: icon.0 as usize,
                        id: TRAY_ID,
                        host_owned: false,
                        subclassed,
                    });
                }
                return Ok(());
            }
            Err(error) => {
                if subclassed {
                    unsafe {
                        let _ = RemoveWindowSubclass(main_hwnd, Some(tray_proc), SUBCLASS_ID);
                    }
                }
                super::tray_log(
                    app,
                    &format!("native tray on main HWND failed ({error}); trying a host window"),
                );
            }
        }

        let host = match create_host_window() {
            Ok(hwnd) => hwnd,
            Err(error) => {
                unsafe {
                    let _ = DestroyIcon(icon);
                }
                return Err(error);
            }
        };
        if let Err(error) = notify_add(host, icon) {
            unsafe {
                let _ = DestroyWindow(host);
                let _ = DestroyIcon(icon);
            }
            return Err(error);
        }
        if let Ok(mut current) = CURRENT.lock() {
            *current = Some(NativeTray {
                hwnd: host.0 as usize,
                icon: icon.0 as usize,
                id: TRAY_ID,
                host_owned: true,
                subclassed: false,
            });
        }
        Ok(())
    }

    pub fn remove() {
        let state = CURRENT.lock().ok().and_then(|mut current| current.take());
        let Some(state) = state else {
            return;
        };
        unsafe {
            let hwnd = HWND(state.hwnd as *mut core::ffi::c_void);
            let data = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: state.id,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            let _ = DestroyIcon(HICON(state.icon as *mut core::ffi::c_void));
            if state.subclassed {
                let _ = RemoveWindowSubclass(hwnd, Some(tray_proc), SUBCLASS_ID);
            }
            if state.host_owned {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

#[cfg(windows)]
fn process_integrity_name() -> String {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Security::{
        GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenIntegrityLevel,
        TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = Default::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return "unknown (OpenProcessToken)".into();
        }
        let mut size = 0u32;
        let _ = GetTokenInformation(token, TokenIntegrityLevel, None, 0, &mut size);
        if size == 0 {
            let _ = CloseHandle(token);
            return "unknown (size)".into();
        }
        let mut buffer = vec![0u8; size as usize];
        if GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some(buffer.as_mut_ptr().cast()),
            size,
            &mut size,
        )
        .is_err()
        {
            let _ = CloseHandle(token);
            return "unknown (GetTokenInformation)".into();
        }
        let _ = CloseHandle(token);
        let label = &*(buffer.as_ptr() as *const TOKEN_MANDATORY_LABEL);
        let sid = label.Label.Sid;
        let count = *GetSidSubAuthorityCount(sid);
        if count == 0 {
            return "unknown (empty sid)".into();
        }
        let rid = *GetSidSubAuthority(sid, u32::from(count) - 1);
        match rid {
            0x1000 => "Low".into(),
            0x2000 => "Medium".into(),
            0x2100 => "Medium+".into(),
            0x3000 => "High".into(),
            0x4000 => "System".into(),
            other => format!("0x{other:x}"),
        }
    }
}

#[cfg(windows)]
fn protect_host_integrity(app: &tauri::AppHandle) {
    let exe = std::env::current_exe()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| "<unknown>".into());
    tray_log(
        app,
        &format!(
            "protect_host_integrity: process={} exe={}",
            process_integrity_name(),
            exe
        ),
    );
}

fn build_tauri_tray(app: &tauri::AppHandle) -> tauri::Result<tauri::tray::TrayIcon> {
    let show = MenuItem::with_id(app, "show", "显示 Xgrass", true, None::<&str>)?;
    let capture = MenuItem::with_id(app, "screenshot", "截图", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &capture, &quit])?;
    // Prefer a small 32x32 PNG: `image-ico` still fails to decode some valid
    // ICO files on Windows, while a PNG always yields usable RGBA pixels.
    let icon = match tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png")) {
        Ok(icon) => icon,
        Err(png_error) => {
            tray_log(
                app,
                &format!("tray.png decode failed ({png_error}); falling back to tray.ico"),
            );
            tauri::image::Image::from_bytes(include_bytes!("../icons/tray.ico"))?
        }
    };

    // Use a tray id distinct from the window label ("main"). Tauri indexes its
    // resource table by id, and a shared id lets the window evict the tray.
    TrayIconBuilder::with_id("tray")
        .icon(icon)
        .tooltip("Xgrass Chat")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "screenshot" => screenshot::start(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)
}

fn store_tray(app: &tauri::AppHandle, tray: tauri::tray::TrayIcon) {
    if let Some(state) = app.try_state::<AppState>() {
        match state.tray.lock() {
            Ok(mut slot) => {
                *slot = Some(tray);
                tray_log(app, "tray handle stored in AppState");
                return;
            }
            Err(error) => tray_log(app, &format!("tray mutex poisoned: {error}")),
        }
    }
    // Dropping the handle is safe: Tauri's resource table still owns a clone.
    tray_log(
        app,
        "AppState unavailable; Tauri resource table keeps the tray alive",
    );
}

#[cfg(windows)]
fn use_native_fallback(
    app: &tauri::AppHandle,
    original: Option<tauri::Error>,
) -> Result<(), String> {
    match windows_tray::install(app) {
        Ok(()) => {
            tray_log(
                app,
                "native fallback tray registered with Shell_NotifyIconW",
            );
            Ok(())
        }
        Err(error) => {
            tray_log(app, &format!("native fallback tray failed: {error}"));
            match original {
                Some(original) => Err(format!("{original}; native fallback: {error}")),
                None => Err(error),
            }
        }
    }
}

fn setup_tray(app: &tauri::AppHandle) -> Result<(), String> {
    #[cfg(windows)]
    tray_log(
        app,
        &format!("setup_tray: start integrity={}", process_integrity_name()),
    );
    #[cfg(not(windows))]
    tray_log(app, "setup_tray: start");

    // The native fallback is idempotent and must win over creating a second
    // Tauri tray on the next `Ready` pass.
    #[cfg(windows)]
    if windows_tray::is_installed() {
        tray_log(app, "setup_tray: native fallback already active");
        return Ok(());
    }

    if let Some(existing) = app.tray_by_id("tray") {
        tray_log(app, "setup_tray: Tauri tray already exists");
        if let Err(error) = existing.set_visible(true) {
            tray_log(
                app,
                &format!("existing tray set_visible(true) failed: {error}"),
            );
        }
        #[cfg(windows)]
        log_tray_rect(app, "existing Tauri tray", existing.rect());
        store_tray(app, existing);
        return Ok(());
    }

    let tray = match build_tauri_tray(app) {
        Ok(tray) => tray,
        Err(error) => {
            tray_log(app, &format!("Tauri tray build failed: {error}"));
            #[cfg(windows)]
            return use_native_fallback(app, Some(error));
            #[cfg(not(windows))]
            return Err(error.to_string());
        }
    };
    tray_log(app, "Tauri tray built");

    // Explicit visibility: some notification-area states start hidden. A
    // failure here must not throw away the tray that was just created.
    if let Err(error) = tray.set_visible(true) {
        tray_log(app, &format!("tray set_visible(true) failed: {error}"));
    }

    #[cfg(windows)]
    {
        let registered = log_tray_rect(app, "Tauri tray", tray.rect());
        if !registered {
            // `rect()` is None both when Explorer has not laid the icon out
            // yet and when NIM_ADD silently failed. Try the native path
            // without dropping the Tauri handle first; only remove it if the
            // native ADD actually succeeds (otherwise we would have no icon).
            match windows_tray::install(app) {
                Ok(()) => {
                    tray_log(
                        app,
                        "native fallback tray registered with Shell_NotifyIconW",
                    );
                    drop(tray);
                    let _ = app.remove_tray_by_id("tray");
                    return Ok(());
                }
                Err(error) => {
                    tray_log(
                        app,
                        &format!("native fallback tray failed: {error}; keeping Tauri tray"),
                    );
                }
            }
        }
        store_tray(app, tray);
        return Ok(());
    }

    #[cfg(not(windows))]
    {
        store_tray(app, tray);
        Ok(())
    }
}

#[cfg(windows)]
fn log_tray_rect(
    app: &tauri::AppHandle,
    label: &str,
    rect: tauri::Result<Option<tauri::Rect>>,
) -> bool {
    match rect {
        Ok(Some(rect)) => {
            tray_log(app, &format!("{label} registered at {:?}", rect.position));
            true
        }
        Ok(None) => {
            tray_log(app, &format!("{label} has no notification-area rect yet"));
            false
        }
        Err(error) => {
            tray_log(app, &format!("{label} rect probe failed: {error}"));
            false
        }
    }
}

/// What the lead and its workers are doing right now, so a system
/// notification fires only once the whole round has settled.
#[derive(Default)]
struct ActivityTracker {
    /// The lead has an open run (`turn-start` seen, `done` not yet).
    main_running: bool,
    /// Task ids of workers that are still running.
    workers: std::collections::HashSet<i64>,
    /// Bumped by every activity event; a pending notification is dropped when
    /// the counter moved while it waited.
    generation: u64,
}

/// A quiet period after the last settling event. A worker report or a queued
/// message can start the next run right away, and that must not notify.
const NOTIFY_QUIET_MS: u64 = 2000;

/// The window is not in front of the user: hidden in the tray, minimized or
/// simply without focus.
fn window_needs_attention(app: &tauri::AppHandle) -> bool {
    match app.get_webview_window("main") {
        Some(window) => {
            let visible = window.is_visible().unwrap_or(true);
            let minimized = window.is_minimized().unwrap_or(false);
            let focused = window.is_focused().unwrap_or(false);
            !visible || minimized || !focused
        }
        None => true,
    }
}

fn notify_round_done(app: &tauri::AppHandle) {
    let english = app
        .try_state::<AppState>()
        .and_then(|state| {
            state
                .service
                .settings()
                .get("locale")
                .and_then(Value::as_str)
                .map(|locale| locale.to_ascii_lowercase().starts_with("en"))
        })
        .unwrap_or(false);
    let (title, body) = if english {
        ("Xgrass Chat", "The reply is ready.")
    } else {
        ("Xgrass Chat", "回复已完成")
    };
    set_unread(
        app,
        UNREAD_DONE.load(std::sync::atomic::Ordering::SeqCst) + 1,
    );
    // Taskbar flash (Windows), Dock bounce (macOS) or urgency hint (Linux).
    // It needs no notification permission, so it still reaches the user when
    // toasts are muted (Focus Assist, Do Not Disturb) or no notification
    // daemon is running.
    if let Some(window) = app.get_webview_window("main") {
        if window.is_visible().unwrap_or(false) {
            let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
        }
    }
    // The toast call goes through the platform notification service (WinRT,
    // NSUserNotification, D-Bus) and can block, so keep it off the async
    // worker threads.
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // macOS only shows toasts after the user grants permission, and the
        // plugin never asks on its own: without this the call is a silent
        // no-op. Ask once while the state is undecided.
        let notification = app.notification();
        let mut state = notification.permission_state();
        if matches!(
            state,
            Ok(tauri_plugin_notification::PermissionState::Prompt
                | tauri_plugin_notification::PermissionState::PromptWithRationale)
        ) {
            state = notification.request_permission();
        }
        if matches!(
            state,
            Ok(tauri_plugin_notification::PermissionState::Denied)
        ) {
            eprintln!("notification skipped: permission denied by the user");
            return;
        }
        if let Err(error) = app.notification().builder().title(title).body(body).show() {
            eprintln!("notification failed: {error}");
        }
    });
}

/// Feed one chat event into the tracker. When a run, a worker or a worker
/// report settles, wait for a quiet period and then notify if the window is
/// not focused and nothing else is running.
fn observe_activity(
    app: &tauri::AppHandle,
    activity: &Arc<std::sync::Mutex<ActivityTracker>>,
    event: &Value,
) {
    let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
    let agent = event.get("agent");
    let task_id = agent
        .and_then(|agent| agent.get("taskId"))
        .and_then(Value::as_i64);
    let status = agent
        .and_then(|agent| agent.get("status"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut settled = false;
    let generation;
    {
        let mut state = activity.lock().unwrap_or_else(|error| error.into_inner());
        match kind {
            "turn-start" => state.main_running = true,
            "done" => {
                state.main_running = false;
                settled = true;
            }
            "subagent" => {
                if let Some(id) = task_id {
                    match status {
                        "working" => {
                            state.workers.insert(id);
                        }
                        "interrupted" => {
                            state.workers.remove(&id);
                        }
                        // `sleeping` also appears between a worker's own turns.
                        _ => {}
                    }
                }
            }
            "subagent-settled" => {
                if let Some(id) = task_id {
                    state.workers.remove(&id);
                }
                settled = true;
            }
            "subagent-report" => settled = true,
            _ => return,
        }
        state.generation += 1;
        generation = state.generation;
    }
    if !settled {
        return;
    }
    let app = app.clone();
    let activity = Arc::clone(activity);
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(NOTIFY_QUIET_MS)).await;
        let idle = {
            let state = activity.lock().unwrap_or_else(|error| error.into_inner());
            state.generation == generation && !state.main_running && state.workers.is_empty()
        };
        if idle && window_needs_attention(&app) {
            notify_round_done(&app);
        }
    });
}

fn main() {
    tauri::Builder::default()
        // Must be registered first: the second launch hands its arguments to
        // this callback and then exits, so the existing process can surface
        // the window it hid in the tray.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        // Windows writes the login item under HKCU\...\Run; macOS installs a
        // LaunchAgent. The OS is the source of truth, not the app database.
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        // Serves the frozen screenshot BMP to the overlay without a 33MB IPC
        // payload; see `screenshot::protocol_response`.
        .register_uri_scheme_protocol(screenshot::PROTOCOL, |ctx, request| {
            screenshot::protocol_response(ctx.app_handle(), &request)
        })
        .setup(|app| {
            let config = Config::from_env()?;
            // `setup` runs on the main thread, outside Tokio. Build and start
            // the service inside Tauri's runtime so its event pump and
            // scheduler can spawn.
            let service = tauri::async_runtime::block_on(async move {
                let service = ChatService::new(config).await?;
                service.start();
                Ok::<_, String>(service)
            })?;

            let data_dir = service.data_dir();
            let handle = app.handle().clone();
            let mut receiver = service.subscribe();
            let activity = Arc::new(std::sync::Mutex::new(ActivityTracker::default()));
            tauri::async_runtime::spawn(async move {
                loop {
                    match receiver.recv().await {
                        Ok(event) => {
                            let signal = serde_json::to_value(&event).ok();
                            let _ = handle.emit("chat-event", event);
                            if let Some(signal) = signal {
                                observe_activity(&handle, &activity, &signal);
                            }
                        }
                        // A slow webview must not end the forwarder: keep
                        // emitting from the oldest retained event so the run
                        // still closes instead of freezing in "running".
                        Err(broadcast::error::RecvError::Lagged(skipped)) => {
                            eprintln!("chat-event forwarder lagged {skipped} events");
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            });

            // Previews use convertFileSrc(path), including workspaces outside
            // `$HOME`; allow the startup workspace and its uploads now, and
            // extend the scope whenever settings switch workspaces.
            if let Some(workdir) = service.settings().get("workdir").and_then(Value::as_str) {
                allow_asset_root(app.handle(), workdir);
            }
            app.manage(AppState {
                service: Arc::new(service),
                data_dir,
                tray: std::sync::Mutex::new(None),
            });
            // The overlay and its hotkey need the chat service for the stored
            // accelerator, so this runs after `AppState` is managed.
            app.manage(screenshot::ScreenshotState::default());
            screenshot::init(app.handle());
            #[cfg(windows)]
            protect_host_integrity(app.handle());
            if let Some(window) = app.get_webview_window("main") {
                style_window(&window);
            }
            // Try during setup, when the main HWND already exists, so a tray is
            // present even if the later `Ready` pass cannot create one.
            if let Err(error) = setup_tray(app.handle()) {
                tray_log(
                    app.handle(),
                    &format!("setup_tray during setup failed: {error}"),
                );
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window hides it in the tray. Left-click the tray
            // icon (or the menu item) to show it again; use the tray menu to quit.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                    // Accessory must be set after hiding: AppKit rejects the
                    // switch while the window is still visible.
                    hide_dock(window.app_handle());
                } else if window.label() == screenshot::WINDOW_LABEL {
                    // Alt+F4 on the overlay must hide it instead of leaving a
                    // stale full-screen window behind.
                    api.prevent_close();
                    screenshot::cancel(window.app_handle());
                }
            }
            if window.label() == "main" {
                if let tauri::WindowEvent::Focused(true) = event {
                    clear_unread(window.app_handle());
                }
            }
            if window.label() == screenshot::WINDOW_LABEL {
                match event {
                    tauri::WindowEvent::Resized(_)
                    | tauri::WindowEvent::ScaleFactorChanged { .. } => {
                        screenshot::refit(window.app_handle());
                    }
                    _ => {}
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            chat_send,
            chat_read_file,
            chat_preview_bytes,
            chat_steer,
            chat_abort,
            chat_compact,
            chat_answer_approval,
            chat_answer_question,
            chat_cancel_question,
            chat_set_mode,
            chat_answer_plan_review,
            chat_workspace_entries,
            chat_history,
            chat_history_older,
            chat_task_preview,
            chat_kb_page,
            chat_meta,
            chat_schedules,
            chat_settings,
            chat_check_cua,
            chat_revoke_cua,
            chat_clear_browser_profile,
            chat_apply_settings,
            chat_providers,
            chat_env_status,
            chat_list_remote_models,
            chat_save_provider,
            chat_delete_provider,
            chat_select_model,
            chat_set_worker_models,
            chat_interrupt_subagent,
            chat_save_mcp,
            chat_toggle_mcp,
            chat_delete_mcp,
            chat_create_skill,
            chat_toggle_skill,
            chat_open_skills_dir,
            chat_open_url,
            chat_open_path,
            chat_reveal_path,
            chat_appearance,
            apps_list,
            apps_get,
            apps_start,
            apps_stop,
            apps_open,
            apps_close,
            apps_install_zip,
            apps_export_zip,
            apps_uninstall,
            apps_send_message,
            chat_autostart_enabled,
            chat_set_autostart,
            window_chrome,
            screenshot::start_screenshot,
            screenshot::get_screenshot_shortcut,
            screenshot::suspend_screenshot_shortcut,
            screenshot::resume_screenshot_shortcut,
            screenshot::set_screenshot_shortcut,
            screenshot::screenshot_frame,
            screenshot::finish_screenshot,
            screenshot::take_screenshot_crop,
            screenshot::save_screenshot,
            screenshot::cancel_screenshot
        ])
        .build(tauri::generate_context!())
        .expect("error while building Xgrass Chat")
        .run(|app, event| match event {
            // The notification area is only reliable once Tauri reports Ready;
            // during `setup` the message-loop owner or window handle may not
            // exist yet, which made the tray silently fail on Windows. Calling
            // the same idempotent function in both places covers either order.
            tauri::RunEvent::Ready => {
                if let Err(error) = setup_tray(app) {
                    tray_log(app, &format!("failed to create tray icon: {error}"));
                }
            }
            tauri::RunEvent::Exit => {
                // Tear down worker browsers before the process disappears;
                // Chromium is a separate tree and must not be orphaned.
                let service = app.state::<AppState>().service.clone();
                tauri::async_runtime::block_on(service.shutdown_capabilities());
                #[cfg(windows)]
                windows_tray::remove();
            }
            _ => {}
        });
}
