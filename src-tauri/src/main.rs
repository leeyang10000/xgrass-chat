// The desktop shell is a GUI app in both debug and release builds: never open
// the Windows console window.
#![windows_subsystem = "windows"]

use std::sync::Arc;

use base64::Engine as _;
use serde_json::Value;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, State};
use tokio::sync::broadcast;
use xgrass_core::{
    AttachmentInput, ChatService, Config, McpServerInput, ProviderInput, QuestionAnswer, Settings,
    WorkspaceMention,
};

struct AppState {
    service: Arc<ChatService>,
    data_dir: std::path::PathBuf,
}

/// Append one tray diagnostic line. The GUI subsystem swallows stderr, so a
/// tray failure has to leave a file behind to be diagnosable.
fn tray_log(app: &tauri::AppHandle, message: &str) {
    use std::io::Write as _;
    let Some(state) = app.try_state::<AppState>() else {
        eprintln!("tray: {message}");
        return;
    };
    let path = state.data_dir.join("tray.log");
    let result = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| writeln!(file, "{message}"));
    if let Err(error) = result {
        eprintln!("tray: {message} (log {}: {error})", path.display());
    }
}

#[tauri::command]
async fn chat_send(
    state: State<'_, AppState>,
    text: String,
    attachments: Option<Vec<AttachmentInput>>,
    mentions: Option<Vec<WorkspaceMention>>,
    now: Option<bool>,
) -> Result<(), String> {
    let attachments = attachments.unwrap_or_default();
    let mentions = mentions.unwrap_or_default();
    if now.unwrap_or(false) {
        state
            .service
            .send_user_message_now(text, attachments, mentions)
            .await
    } else {
        state.service.send_user_message(text, attachments, mentions)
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
) -> Result<(), String> {
    state.service.steer_user_message(
        text,
        attachments.unwrap_or_default(),
        mentions.unwrap_or_default(),
    )
}

#[tauri::command]
fn chat_abort(state: State<'_, AppState>) {
    state.service.abort();
}

#[tauri::command]
fn chat_answer_approval(
    state: State<'_, AppState>,
    request_id: String,
    allowed: bool,
) -> Result<(), String> {
    state.service.answer_approval(&request_id, allowed)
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
fn chat_user_terminal_list(state: State<'_, AppState>) -> Value {
    state.service.user_terminal_list()
}

#[tauri::command]
fn chat_user_terminal_create(
    state: State<'_, AppState>,
    name: Option<String>,
) -> Result<Value, String> {
    state.service.user_terminal_create(name)
}

#[tauri::command]
fn chat_user_terminal_input(
    state: State<'_, AppState>,
    id: String,
    text: String,
) -> Result<(), String> {
    state.service.user_terminal_input(&id, &text)
}

#[tauri::command]
fn chat_user_terminal_write(
    state: State<'_, AppState>,
    id: String,
    text: String,
) -> Result<(), String> {
    state.service.user_terminal_write(&id, &text)
}

#[tauri::command]
fn chat_user_terminal_read(
    state: State<'_, AppState>,
    id: String,
    lines: Option<usize>,
) -> Result<Value, String> {
    state
        .service
        .user_terminal_read(&id, lines.unwrap_or(500).clamp(1, 4000))
}

#[tauri::command]
fn chat_user_terminal_snapshot(state: State<'_, AppState>, id: String) -> Result<Value, String> {
    state.service.user_terminal_snapshot(&id)
}

#[tauri::command]
fn chat_user_terminal_resize(
    state: State<'_, AppState>,
    id: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    state.service.user_terminal_resize(&id, cols, rows)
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
fn chat_user_terminal_close(state: State<'_, AppState>, id: String) {
    state.service.user_terminal_close(&id)
}

#[tauri::command]
fn chat_history(state: State<'_, AppState>) -> Value {
    state.service.history()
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

#[tauri::command]
fn chat_appearance(
    state: State<'_, AppState>,
    theme: Option<String>,
    palette: Option<String>,
    locale: Option<String>,
    busy_send: Option<String>,
    font_size: Option<u32>,
) -> Result<Value, String> {
    state
        .service
        .save_appearance(theme, palette, locale, busy_send, font_size)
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

/// Style the borderless window so it blends with native chrome: four rounded
/// corners, no system border, and the native drop shadow.
#[cfg(windows)]
fn style_window(window: &tauri::WebviewWindow) {
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };

    let Ok(hwnd) = window.hwnd() else { return };

    unsafe {
        // Windows 11 (build 22000+) rounds all four corners when asked. The
        // attribute is unknown to Windows 10, which returns E_INVALIDARG and
        // keeps its native square corners; ignoring the result covers both.
        let corner_preference = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner_preference as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&corner_preference) as u32,
        );

        // Also hide the thin DWM frame Windows draws around borderless
        // windows. DWMWA_COLOR_NONE is another Windows 11-only attribute, so
        // this is a no-op on older releases.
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
/// macOS 27 Golden Gate onward. Clipping the content view keeps the rounded
/// shape crisp and anti-aliased over the desktop.
#[cfg(target_os = "macos")]
fn style_window(window: &tauri::WebviewWindow) {
    use objc2_app_kit::{NSColor, NSWindow};
    use objc2_foundation::NSProcessInfo;
    use objc2_quartz_core::kCACornerCurveContinuous;

    let major = NSProcessInfo::processInfo()
        .operatingSystemVersion()
        .majorVersion;
    let radius = match major {
        27.. => MACOS_RADIUS_GOLDEN_GATE,
        26 => MACOS_RADIUS_TAHOE,
        11..=25 => MACOS_RADIUS_BIG_SUR,
        // Borderless windows were square before Big Sur.
        _ => 0.0,
    };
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
fn style_window(_window: &tauri::WebviewWindow) {}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn setup_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "显示 Xgrass", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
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
    let tray = TrayIconBuilder::with_id("tray")
        .icon(icon)
        .tooltip("Xgrass Chat")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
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
        .build(app)?;
    // Explicit visibility: some notification-area states start hidden. A
    // failure here must not throw away the tray that was just created.
    if let Err(error) = tray.set_visible(true) {
        tray_log(app, &format!("tray set_visible(true) failed: {error}"));
    }

    // Keep the tray icon alive for the whole application lifetime. Tauri also
    // registers it in the resource table, but keeping the handle makes that
    // contract explicit.
    app.manage(tray);
    tray_log(app, "tray created");
    Ok(())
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
            tauri::async_runtime::spawn(async move {
                loop {
                    match receiver.recv().await {
                        Ok(event) => {
                            let _ = handle.emit("chat-event", event);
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
            });
            if let Some(window) = app.get_webview_window("main") {
                style_window(&window);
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
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            chat_send,
            chat_read_file,
            chat_preview_bytes,
            chat_steer,
            chat_abort,
            chat_answer_approval,
            chat_answer_question,
            chat_cancel_question,
            chat_set_mode,
            chat_answer_plan_review,
            chat_user_terminal_list,
            chat_user_terminal_create,
            chat_user_terminal_input,
            chat_user_terminal_write,
            chat_user_terminal_read,
            chat_user_terminal_snapshot,
            chat_user_terminal_resize,
            chat_user_terminal_close,
            chat_workspace_entries,
            chat_history,
            chat_meta,
            chat_schedules,
            chat_settings,
            chat_apply_settings,
            chat_providers,
            chat_env_status,
            chat_list_remote_models,
            chat_save_provider,
            chat_delete_provider,
            chat_select_model,
            chat_save_mcp,
            chat_toggle_mcp,
            chat_delete_mcp,
            chat_create_skill,
            chat_toggle_skill,
            chat_open_skills_dir,
            chat_appearance,
            chat_autostart_enabled,
            chat_set_autostart
        ])
        .build(tauri::generate_context!())
        .expect("error while building Xgrass Chat")
        .run(|app, event| {
            // The notification area is only reliable once Tauri reports Ready;
            // during `setup` the message-loop owner or window handle may not
            // exist yet, which made the tray silently fail on Windows.
            if let tauri::RunEvent::Ready = event {
                if let Err(error) = setup_tray(app) {
                    tray_log(app, &format!("failed to create tray icon: {error}"));
                }
            }
        });
}
