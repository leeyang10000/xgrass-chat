// The desktop shell is a GUI app in both debug and release builds: never open
// the Windows console window.
#![windows_subsystem = "windows"]

use std::io::Write as _;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use futures::StreamExt;
use serde_json::{json, Value};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::{PermissionKind, PermissionResponse};
use tauri::{Emitter, Manager, State, WebviewWindowBuilder};
use tauri_plugin_notification::NotificationExt;

mod app_proxy;
mod cua_preview;
mod desktop_prefs;
mod diagnostics;
mod dictation;
mod lan;
mod lan_cert;
mod round_notify;
mod screenshot;
mod secure_store;
mod sidecar;
mod system_suspend;
mod tts_out;

use round_notify::{apply_activity_event, notice_body, ActivityTracker, PendingNotice};

use sidecar::{SidecarInfo, SidecarManager};

struct AppState {
    prefs_dir: PathBuf,
    sidecar: Arc<SidecarManager>,
    /// Keep the Tauri tray handle for the whole process lifetime.
    tray: std::sync::Mutex<Option<tauri::tray::TrayIcon>>,
}

/// Append one tray diagnostic line. The GUI subsystem swallows stderr, so a
/// tray failure has to leave a file behind to be diagnosable.
fn write_tray_log(extra_dir: Option<&std::path::Path>, message: &str) {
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
        .map(|state| state.prefs_dir.clone());
    write_tray_log(extra.as_deref(), message);
}

fn dropped_file_name(path: &std::path::Path) -> String {
    path.file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("attachment")
        .to_string()
}

/// Metadata for an OS-dropped path without reading bytes. Audio and video
/// stay on disk and are copied by the harness; they must not enter the webview.
#[tauri::command]
fn chat_stat_file(path: String) -> Result<Value, String> {
    let path = std::path::PathBuf::from(path);
    let metadata = std::fs::metadata(&path).map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("Dropped path is not a file".to_string());
    }
    Ok(json!({
        "name": dropped_file_name(&path),
        "size": metadata.len(),
    }))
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
    let name = dropped_file_name(&path);
    let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(json!({ "name": name, "data": data }))
}

fn is_http_url(value: &str) -> bool {
    (value.starts_with("http://") || value.starts_with("https://"))
        && !value.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// Nested page frames inherit the AppPane sandbox. This rewriter matches the
/// engine-tab script: http(s) clicks become `window.open`, which the main
/// window's `on_new_window` handler turns into an in-app Browser tab.
/// Skip the host UI, skip `/apps/` chrome, and leave hash-only jumps alone.
const WEBVIEW_LINK_NEW_TAB_SCRIPT: &str = r#"(function(){
  try { if (window.top === window) return; } catch (error) { return; }
  var loc = window.location;
  if (loc.protocol !== 'http:' && loc.protocol !== 'https:') return;
  if (loc.pathname.indexOf('/apps/') !== -1) return;
  if (window.__xgrassLinkNewTab) return;
  window.__xgrassLinkNewTab = true;
  document.addEventListener('click', function(event) {
    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    var node = event.target;
    var a = node && node.closest ? node.closest('a[href]') : null;
    if (!a) return;
    var href = a.getAttribute('href') || '';
    if (!href || href.charAt(0) === '#') return;
    var url;
    try { url = new URL(a.href, loc.href); } catch (error) { return; }
    if (url.protocol !== 'http:' && url.protocol !== 'https:') return;
    if (url.origin === loc.origin && url.pathname === loc.pathname && url.search === loc.search) return;
    event.preventDefault();
    event.stopPropagation();
    window.open(url.href, '_blank', 'noopener');
  }, true);
})();"#;

fn desktop_open_url_href(url: &url::Url) -> Option<&str> {
    if url.scheme() != "http" && url.scheme() != "https" {
        return None;
    }
    let href = url.as_str();
    is_http_url(href).then_some(href)
}

fn emit_desktop_open_url(app: &tauri::AppHandle, url: &url::Url) {
    let Some(href) = desktop_open_url_href(url) else {
        return;
    };
    let _ = app.emit("desktop-open-url", json!({ "url": href }));
}

fn create_main_window(
    app: &tauri::App,
) -> Result<tauri::WebviewWindow, Box<dyn std::error::Error>> {
    let window_config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == "main")
        .cloned()
        .ok_or_else(|| "main window config is missing".to_string())?;
    let handle = app.handle().clone();
    let builder = WebviewWindowBuilder::from_config(app.handle(), &window_config)?
        .initialization_script_for_all_frames(WEBVIEW_LINK_NEW_TAB_SCRIPT)
        .on_permission_request(|_, kind| match kind {
            PermissionKind::Microphone => PermissionResponse::Allow,
            _ => PermissionResponse::Default,
        })
        .on_new_window(move |url, _features| {
            emit_desktop_open_url(&handle, &url);
            tauri::webview::NewWindowResponse::Deny
        });
    // Native traffic lights (and their hover tile menu) require a real
    // Overlay title bar. Windows/Linux keep the custom HTML caption.
    // Do not set wry's `traffic_light_position`: it re-insets from
    // `drawRect` using `buttonHeight + y` and fights the 42pt centered
    // layout below, which makes the lights drift during live resize.
    #[cfg(target_os = "macos")]
    let builder = builder
        .decorations(true)
        .hidden_title(true)
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .initialization_script("document.documentElement.classList.add('tauri-macos');")
        .on_page_load(|window, payload| {
            if payload.event() == tauri::webview::PageLoadEvent::Finished {
                restyle_macos_ns_handle(&window);
            }
        });
    Ok(builder.build()?)
}

/// Open an http(s) URL in the system browser. Local-only desktop IPC.
#[tauri::command]
fn chat_open_url(url: String) -> Result<Value, String> {
    if !is_http_url(&url) {
        return Err("只支持 http 和 https 链接".into());
    }
    open_external(&url)?;
    Ok(json!({ "ok": true }))
}

/// Open a local file with the OS default handler (own-machine paths only; the
/// UI hides this capability for remote nodes).
#[tauri::command]
fn desktop_open_path(path: String) -> Result<Value, String> {
    if path.trim().is_empty() {
        return Err("路径为空".into());
    }
    open_external(&path)?;
    Ok(json!({ "ok": true }))
}

/// Write bytes to a temp file and open them with the OS default handler.
/// Used for fence previews and remote attachments that have no local path.
#[tauri::command]
fn desktop_open_bytes(name: String, data: String) -> Result<Value, String> {
    const MAX_BYTES: usize = 64 * 1024 * 1024;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .map_err(|_| "文件内容无效".to_string())?;
    if bytes.len() > MAX_BYTES {
        return Err("文件过大，无法外部打开".into());
    }
    let file_name = safe_open_file_name(&name);
    let dir = std::env::temp_dir()
        .join("xgrass-open")
        .join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let path = dir.join(&file_name);
    std::fs::write(&path, &bytes).map_err(|error| error.to_string())?;
    open_external(&path.to_string_lossy())?;
    Ok(json!({ "ok": true }))
}

fn safe_open_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let mut cleaned = String::with_capacity(base.len());
    for ch in base.chars() {
        if ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            cleaned.push('_');
        } else {
            cleaned.push(ch);
        }
    }
    let trimmed = cleaned.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "preview".into()
    } else {
        trimmed.to_string()
    }
}

/// Reveal a local file in the platform file manager.
#[tauri::command]
fn desktop_reveal_path(path: String) -> Result<Value, String> {
    if path.trim().is_empty() {
        return Err("路径为空".into());
    }
    let target = std::path::Path::new(&path);
    #[cfg(windows)]
    {
        let status = std::process::Command::new("explorer")
            .arg(format!("/select,{}", target.display()))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| error.to_string())?;
        let _ = status;
        return Ok(json!({ "ok": true }));
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .args(["-R", &path])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| error.to_string())?;
        return Ok(json!({ "ok": true }));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let parent = target.parent().unwrap_or(target);
        std::process::Command::new("xdg-open")
            .arg(parent)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| error.to_string())?;
        return Ok(json!({ "ok": true }));
    }
}

/// Open a local directory in the OS file manager.
#[tauri::command]
fn desktop_open_directory(path: String) -> Result<Value, String> {
    if path.trim().is_empty() {
        return Err("路径为空".into());
    }
    std::fs::create_dir_all(&path).map_err(|error| error.to_string())?;
    open_external(&path)?;
    Ok(json!({ "ok": true }))
}

fn open_external(target: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", target])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| error.to_string())?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(target)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| error.to_string())?;
        return Ok(());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(target)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| error.to_string())?;
        return Ok(());
    }
}

#[tauri::command]
fn desktop_pref_get(app: tauri::AppHandle, key: String) -> Option<String> {
    desktop_prefs::get_pref(&app, &key)
}

#[tauri::command]
fn desktop_pref_set(app: tauri::AppHandle, key: String, value: String) -> Result<(), String> {
    desktop_prefs::set_pref(&app, &key, &value)
}

#[tauri::command]
fn desktop_server_url_pref_get(app: tauri::AppHandle) -> desktop_prefs::ServerUrlPrefRead {
    desktop_prefs::read_server_url_pref(&app)
}

#[tauri::command]
fn session_diag_log(app: tauri::AppHandle, event: Value) {
    diagnostics::log_session_event(&app, &event);
}

#[tauri::command]
fn sidecar_info(state: State<'_, Arc<SidecarManager>>) -> SidecarInfo {
    state.info()
}

#[tauri::command]
async fn sidecar_restart(state: State<'_, Arc<SidecarManager>>) -> Result<SidecarInfo, String> {
    let manager = state.inner().clone();
    Ok(manager.restart().await)
}

/// Consume the single sidecar SSE chain for system notifications. Only the
/// currently selected local sidecar offers this chain; UI event streaming uses
/// its own authenticated fetch stream and does not trigger duplicate toasts.
fn spawn_activity_stream(
    app: tauri::AppHandle,
    sidecar: Arc<SidecarManager>,
    activity: Arc<std::sync::Mutex<ActivityTracker>>,
) {
    tauri::async_runtime::spawn(async move {
        let notify = sidecar.changed();
        let mut current: Option<(String, String, tauri::async_runtime::JoinHandle<()>)> = None;
        loop {
            let info = sidecar.info();
            let want = if info.status == "ready" && info.token_kind == "api" {
                Some((info.origin.clone(), info.token.clone()))
            } else {
                None
            };
            let same = match (&current, &want) {
                (Some((origin, token, _)), Some((wanted_origin, wanted_token))) => {
                    origin == wanted_origin && token == wanted_token
                }
                (None, None) => true,
                _ => false,
            };
            if !same {
                if let Some((_, _, handle)) = current.take() {
                    handle.abort();
                }
                if let Some((origin, token)) = want {
                    let handle = tauri::async_runtime::spawn(stream_activity(
                        app.clone(),
                        Arc::clone(&activity),
                        origin.clone(),
                        token.clone(),
                    ));
                    current = Some((origin, token, handle));
                }
            }
            tokio::select! {
                _ = notify.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
            }
        }
    });
}

async fn stream_activity(
    app: tauri::AppHandle,
    activity: Arc<std::sync::Mutex<ActivityTracker>>,
    origin: String,
    token: String,
) {
    let Ok(client) = reqwest::Client::builder().no_proxy().build() else {
        return;
    };
    loop {
        let response = client
            .get(format!("{origin}/api/events"))
            .bearer_auth(&token)
            .header("Accept", "text/event-stream")
            .send()
            .await;
        let Ok(response) = response else {
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        };
        if response.status().as_u16() == 401 || response.status().as_u16() == 403 {
            // Revoked key: stop this chain until sidecar info changes.
            return;
        }
        if !response.status().is_success() {
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        }
        let mut stream = response.bytes_stream();
        let mut buffer: Vec<u8> = Vec::new();
        let mut data_lines: Vec<String> = Vec::new();
        while let Some(chunk) = stream.next().await {
            let Ok(bytes) = chunk else { break };
            buffer.extend_from_slice(&bytes);
            while let Some(position) = buffer.iter().position(|byte| *byte == b'\n') {
                let mut line_bytes: Vec<u8> = buffer.drain(..=position).collect();
                line_bytes.pop();
                if line_bytes.last() == Some(&b'\r') {
                    line_bytes.pop();
                }
                let line = String::from_utf8_lossy(&line_bytes).to_string();
                if line.is_empty() {
                    if !data_lines.is_empty() {
                        let data = data_lines.join("\n");
                        data_lines.clear();
                        if let Ok(value) = serde_json::from_str::<Value>(&data) {
                            observe_activity(&app, &activity, &value);
                        }
                    }
                    continue;
                }
                if line.starts_with(':') {
                    continue;
                }
                if let Some(value) = line.strip_prefix("data:") {
                    data_lines.push(value.strip_prefix(' ').unwrap_or(value).to_string());
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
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

/// Corner radii AppKit uses for a plain titled window on each macOS generation.
/// Used when the live window does not report `_cornerRadius` (borderless
/// windows often return 0).
#[cfg(target_os = "macos")]
const MACOS_RADIUS_BIG_SUR: f64 = 10.0;
#[cfg(target_os = "macos")]
const MACOS_RADIUS_TAHOE: f64 = 16.0;
/// macOS 27 Golden Gate unified titled and toolbar windows at 16 pt (Tahoe
/// used 16 pt plain / 26 pt toolbar). A larger guess leaves a crescent of
/// desktop between the CSS chrome and the real window mask.
#[cfg(target_os = "macos")]
const MACOS_RADIUS_GOLDEN_GATE: f64 = 16.0;

/// AppKit's private window-chrome radius, in points. Borderless windows
/// typically report 0, in which case the caller falls back to the generation
/// table.
#[cfg(target_os = "macos")]
fn ns_window_reported_radius(ns_window: &objc2_app_kit::NSWindow) -> Option<f64> {
    use objc2::msg_send;
    use objc2::runtime::{NSObjectProtocol, Sel};

    let selector = Sel::register(c"_cornerRadius");
    if !ns_window.respondsToSelector(selector) {
        return None;
    }
    // SAFETY: `_cornerRadius` is an AppKit CGFloat getter on NSWindow when the
    // selector exists. A missing or non-finite value is treated as unknown.
    let radius: f64 = unsafe { msg_send![ns_window, _cornerRadius] };
    (radius.is_finite() && radius > 0.0).then_some(radius)
}

#[cfg(target_os = "macos")]
fn macos_generation_radius() -> f64 {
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

/// Match the corner radius AppKit draws: prefer the live window's reported
/// radius, otherwise the generation default for a plain content window.
#[cfg(target_os = "macos")]
fn chrome_corner_radius(window: &tauri::WebviewWindow) -> f64 {
    use objc2_app_kit::NSWindow;

    if let Ok(ptr) = window.ns_window() {
        // SAFETY: Tauri returns the live NSWindow owned by this webview.
        let ns_window: &NSWindow = unsafe { &*ptr.cast::<NSWindow>() };
        if let Some(radius) = ns_window_reported_radius(ns_window) {
            return radius;
        }
    }
    macos_generation_radius()
}

/// Clip one view to the window's continuous corner. WKWebView paints in its
/// own layer, so the content view's mask alone leaves a square web surface
/// showing through the CSS circular clip — a crescent at each corner.
#[cfg(target_os = "macos")]
fn clip_macos_view(view: &objc2_app_kit::NSView, radius: f64) {
    use objc2::msg_send;
    use objc2::runtime::{NSObjectProtocol, Sel};
    use objc2_app_kit::NSColor;
    use objc2_quartz_core::kCACornerCurveContinuous;

    view.setWantsLayer(true);
    if let Some(layer) = view.layer() {
        layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
        layer.setCornerRadius(radius);
        layer.setMasksToBounds(true);
    }

    let under_page = Sel::register(c"setUnderPageBackgroundColor:");
    if view.respondsToSelector(under_page) {
        let color = NSColor::clearColor();
        let _: () = unsafe { msg_send![view, setUnderPageBackgroundColor: &*color] };
    }
}

/// HTML `.topbar` height, in points. Native traffic lights are centered in this.
#[cfg(target_os = "macos")]
const MACOS_TOPBAR_HEIGHT: f64 = 42.0;
/// Leading inset of the close button, matching a standard macOS overlay title bar.
#[cfg(target_os = "macos")]
const MACOS_TRAFFIC_LIGHT_X: f64 = 16.0;
/// Origin-to-origin spacing (12pt glyph + 8pt gap). Never measure live frames:
/// AppKit stretches the widget cluster during live-resize, which used to feed
/// back into the next layout and make the lights jitter.
#[cfg(target_os = "macos")]
const MACOS_TRAFFIC_LIGHT_SPACING: f64 = 20.0;
/// Caption-button view height. In a 42pt bar, origin.y 14 puts the 12pt
/// glyph on the same midline as the 32px HTML collapse control.
#[cfg(target_os = "macos")]
const MACOS_TRAFFIC_LIGHT_SIZE: f64 = 14.0;

/// AppKit resets the overlay titlebar on every live-resize layout pass,
/// *after* Tauri's `Resized` event. An invisible NSView in the content view
/// re-pins from `drawRect` the same way wry's `WryWebViewParent` does.
/// It must not live in the titlebar: `setFrame` there re-enters layout and
/// overflows the stack when the traffic lights redraw on click.
#[cfg(target_os = "macos")]
mod macos_caption_pin {
    use std::cell::Cell;

    use objc2::rc::Retained;
    use objc2::{define_class, msg_send, ClassType, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{NSAutoresizingMaskOptions, NSView, NSWindowOrderingMode};
    use objc2_foundation::{NSPoint, NSRect};

    thread_local! {
        static PINNING: Cell<bool> = const { Cell::new(false) };
    }

    pub(super) struct CaptionPinIvars;

    define_class!(
        #[unsafe(super(NSView))]
        #[thread_kind = MainThreadOnly]
        #[name = "XgrassCaptionPinView"]
        #[ivars = CaptionPinIvars]
        pub(super) struct CaptionPinView;

        impl CaptionPinView {
            #[unsafe(method_id(hitTest:))]
            fn hit_test(&self, _point: NSPoint) -> Option<Retained<NSView>> {
                None
            }

            #[unsafe(method(isOpaque))]
            fn is_opaque(&self) -> bool {
                false
            }

            #[unsafe(method(drawRect:))]
            fn draw_rect(&self, _dirty: NSRect) {
                self.repin();
            }

            #[unsafe(method(viewDidEndLiveResize))]
            fn view_did_end_live_resize(&self) {
                unsafe {
                    let _: () = msg_send![super(self), viewDidEndLiveResize];
                }
                self.repin();
            }
        }
    );

    impl CaptionPinView {
        fn repin(&self) {
            if let Some(window) = self.window() {
                super::position_macos_caption_buttons(&window);
            }
        }

        pub(super) fn attach(parent: &NSView) {
            for sub in parent.subviews().iter() {
                if sub.class() == Self::class() {
                    return;
                }
            }
            let mtm = MainThreadMarker::from(parent);
            let bounds = parent.bounds();
            let this = Self::alloc(mtm).set_ivars(CaptionPinIvars);
            let pin: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: bounds] };
            pin.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewHeightSizable,
            );
            parent.addSubview_positioned_relativeTo(&pin, NSWindowOrderingMode::Below, None);
        }
    }

    pub(super) fn with_pin_guard(body: impl FnOnce()) {
        if PINNING.with(|flag| flag.replace(true)) {
            return;
        }
        body();
        PINNING.with(|flag| flag.set(false));
    }
}

/// Put close / miniaturize / zoom on the vertical center of the 42pt top bar.
///
/// Button frames live in the widget superview (`NSTitlebarView`), which may
/// fill the 42pt container or sit as a short strip. Always specify the
/// target in **titlebar** space and convert, so y=0 cannot pin the lights
/// to the content-card edge on first show.
#[cfg(target_os = "macos")]
fn position_macos_caption_buttons(ns_window: &objc2_app_kit::NSWindow) {
    use objc2_app_kit::{NSAutoresizingMaskOptions, NSWindowButton};
    use objc2_foundation::NSPoint;

    macos_caption_pin::with_pin_guard(|| {
        let Some(close) = ns_window.standardWindowButton(NSWindowButton::CloseButton) else {
            return;
        };
        let Some(miniaturize) = ns_window.standardWindowButton(NSWindowButton::MiniaturizeButton)
        else {
            return;
        };
        let zoom = ns_window.standardWindowButton(NSWindowButton::ZoomButton);
        // SAFETY: caption buttons are attached to the live titlebar view tree.
        let Some(button_bar) = (unsafe { close.superview() }) else {
            return;
        };
        let Some(title_bar) = (unsafe { button_bar.superview() }) else {
            return;
        };
        let Some(parent_view) = (unsafe { title_bar.superview() }) else {
            return;
        };

        title_bar.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin,
        );
        button_bar.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );

        // Keep the overlay bar 42pt even while AppKit tries to collapse it to
        // the 28pt system titlebar during live-resize. Skip setFrame when
        // already there: writing the titlebar from a layout/draw pass re-enters
        // and overflows the stack (traffic-light clicks redraw the chrome).
        let parent_bounds = parent_view.bounds();
        let mut title_bar_rect = title_bar.frame();
        let origin_y = (parent_bounds.size.height - MACOS_TOPBAR_HEIGHT).max(0.0);
        let title_drifted = (title_bar_rect.size.height - MACOS_TOPBAR_HEIGHT).abs() > 0.75
            || (title_bar_rect.origin.y - origin_y).abs() > 0.75
            || title_bar_rect.origin.x.abs() > 0.75
            || (title_bar_rect.size.width - parent_bounds.size.width).abs() > 0.75;
        if title_drifted {
            title_bar_rect.origin.x = 0.0;
            title_bar_rect.origin.y = origin_y;
            title_bar_rect.size.width = parent_bounds.size.width;
            title_bar_rect.size.height = MACOS_TOPBAR_HEIGHT;
            title_bar.setFrame(title_bar_rect);
        }

        // Leave the widget cluster alone while AppKit is tracking hover/press.
        // Resetting origins on every drawRect steals the close/min/zoom click.
        let hovering = close.isHighlighted()
            || miniaturize.isHighlighted()
            || zoom.as_ref().is_some_and(|button| button.isHighlighted());
        if hovering {
            return;
        }

        let title_bounds = title_bar.bounds();
        let bar_frame = button_bar.frame();
        if (bar_frame.size.height - title_bounds.size.height).abs() > 0.5
            || (bar_frame.size.width - title_bounds.size.width).abs() > 0.5
            || bar_frame.origin.x.abs() > 0.5
            || bar_frame.origin.y.abs() > 0.5
        {
            button_bar.setFrame(title_bounds);
        }

        if !title_drifted {
            return;
        }

        let desired_y = ((MACOS_TOPBAR_HEIGHT - MACOS_TRAFFIC_LIGHT_SIZE) / 2.0).max(0.0);
        let mut buttons = vec![close, miniaturize];
        if let Some(zoom) = zoom {
            buttons.push(zoom);
        }
        for (index, button) in buttons.into_iter().enumerate() {
            // Horizontal only: vertical position is the converted titlebar y.
            button.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMaxXMargin);
            let in_titlebar = NSPoint {
                x: MACOS_TRAFFIC_LIGHT_X + index as f64 * MACOS_TRAFFIC_LIGHT_SPACING,
                y: desired_y,
            };
            let origin = title_bar.convertPoint_toView(in_titlebar, Some(&button_bar));
            let current = button.frame().origin;
            if (current.x - origin.x).abs() > 0.5 || (current.y - origin.y).abs() > 0.5 {
                button.setFrameOrigin(origin);
            }
        }
    });
}

/// Restore frame for windowed maximize (visible desktop, not macOS fullscreen).
#[cfg(target_os = "macos")]
static MACOS_FILL_RESTORE: std::sync::Mutex<Option<[f64; 4]>> = std::sync::Mutex::new(None);
#[cfg(target_os = "macos")]
static MACOS_FILL_WINDOW_NUMBER: std::sync::atomic::AtomicIsize =
    std::sync::atomic::AtomicIsize::new(0);
#[cfg(target_os = "macos")]
static MACOS_FILL_MONITOR_ONCE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "macos")]
fn macos_rect_parts(rect: objc2_foundation::NSRect) -> [f64; 4] {
    [
        rect.origin.x,
        rect.origin.y,
        rect.size.width,
        rect.size.height,
    ]
}

#[cfg(target_os = "macos")]
fn macos_rect_from_parts(parts: [f64; 4]) -> objc2_foundation::NSRect {
    objc2_foundation::NSRect {
        origin: objc2_foundation::NSPoint {
            x: parts[0],
            y: parts[1],
        },
        size: objc2_foundation::NSSize {
            width: parts[2],
            height: parts[3],
        },
    }
}

#[cfg(target_os = "macos")]
fn macos_point_hits_traffic_lights(
    ns_window: &objc2_app_kit::NSWindow,
    loc_in_window: objc2_foundation::NSPoint,
) -> bool {
    use objc2_app_kit::NSWindowButton;

    const SLACK: f64 = 8.0;
    for kind in [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ] {
        let Some(button) = ns_window.standardWindowButton(kind) else {
            continue;
        };
        let point = button.convertPoint_fromView(loc_in_window, None);
        let size = button.bounds().size;
        if point.x >= -SLACK
            && point.y >= -SLACK
            && point.x <= size.width + SLACK
            && point.y <= size.height + SLACK
        {
            return true;
        }
    }
    false
}

#[cfg(target_os = "macos")]
fn macos_frame_matches(a: objc2_foundation::NSRect, b: objc2_foundation::NSRect) -> bool {
    (a.origin.x - b.origin.x).abs() < 4.0
        && (a.origin.y - b.origin.y).abs() < 4.0
        && (a.size.width - b.size.width).abs() < 4.0
        && (a.size.height - b.size.height).abs() < 4.0
}

/// Fill the visible desktop (menu bar and Dock stay). A second call restores.
/// Never uses `toggleFullScreen:`.
#[cfg(target_os = "macos")]
fn toggle_macos_window_fill(ns_window: &objc2_app_kit::NSWindow) {
    use objc2_app_kit::NSWindowStyleMask;

    if ns_window
        .styleMask()
        .contains(NSWindowStyleMask::FullScreen)
    {
        return;
    }
    let Some(screen) = ns_window.screen() else {
        return;
    };
    let visible = screen.visibleFrame();
    let current = ns_window.frame();
    let mut restore = MACOS_FILL_RESTORE
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if macos_frame_matches(current, visible) {
        if let Some(parts) = restore.take() {
            ns_window.setFrame_display_animate(macos_rect_from_parts(parts), true, true);
        }
        return;
    }
    *restore = Some(macos_rect_parts(current));
    ns_window.setFrame_display_animate(visible, true, true);
}

/// Double-click in the 42pt top bar fills the desktop. Swallow the event so
/// AppKit zoom / Tauri `internal_toggle_maximize` cannot race it.
#[cfg(target_os = "macos")]
fn install_macos_titlebar_double_click_fill(ns_window: &objc2_app_kit::NSWindow) {
    use std::ptr::NonNull;

    use block2::RcBlock;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSEvent, NSEventMask};

    MACOS_FILL_WINDOW_NUMBER.store(
        ns_window.windowNumber() as isize,
        std::sync::atomic::Ordering::Relaxed,
    );
    if MACOS_FILL_MONITOR_ONCE.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }

    let block = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
        let event = unsafe { event.as_ref() };
        if event.clickCount() != 2 {
            return event as *const NSEvent as *mut NSEvent;
        }
        let Some(mtm) = MainThreadMarker::new() else {
            return event as *const NSEvent as *mut NSEvent;
        };
        let Some(window) = event.window(mtm) else {
            return event as *const NSEvent as *mut NSEvent;
        };
        if window.windowNumber() as isize
            != MACOS_FILL_WINDOW_NUMBER.load(std::sync::atomic::Ordering::Relaxed)
        {
            return event as *const NSEvent as *mut NSEvent;
        }
        let Some(content) = window.contentView() else {
            return event as *const NSEvent as *mut NSEvent;
        };
        let loc = event.locationInWindow();
        let height = content.bounds().size.height;
        if loc.y < height - MACOS_TOPBAR_HEIGHT || macos_point_hits_traffic_lights(&window, loc) {
            return event as *const NSEvent as *mut NSEvent;
        }
        toggle_macos_window_fill(&window);
        std::ptr::null_mut()
    });
    let monitor = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::LeftMouseUp, &block)
    };
    if let Some(monitor) = monitor {
        std::mem::forget(monitor);
    }
}

#[tauri::command]
fn desktop_toggle_zoom_fill(window: tauri::Window) {
    #[cfg(target_os = "macos")]
    {
        let Ok(ptr) = window.ns_window() else {
            return;
        };
        let ns_window: &objc2_app_kit::NSWindow =
            unsafe { &*ptr.cast::<objc2_app_kit::NSWindow>() };
        toggle_macos_window_fill(ns_window);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = if window.is_maximized().unwrap_or(false) {
            window.unmaximize()
        } else {
            window.maximize()
        };
    }
}

#[cfg(target_os = "macos")]
fn restyle_macos_ns_window(ptr: *mut std::ffi::c_void) {
    // SAFETY: Tauri returns the live NSWindow for this labeled window.
    let ns_window: &objc2_app_kit::NSWindow = unsafe { &*ptr.cast::<objc2_app_kit::NSWindow>() };
    MACOS_FILL_WINDOW_NUMBER.store(
        ns_window.windowNumber() as isize,
        std::sync::atomic::Ordering::Relaxed,
    );
    if let Some(content) = ns_window.contentView() {
        macos_caption_pin::CaptionPinView::attach(&content);
    }
    position_macos_caption_buttons(ns_window);
}

#[cfg(target_os = "macos")]
static MACOS_CAPTION_PIN_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(target_os = "macos")]
fn restyle_macos_caption_now(window: &tauri::Window) {
    let Ok(ptr) = window.ns_window() else {
        return;
    };
    restyle_macos_ns_window(ptr);
}

#[cfg(target_os = "macos")]
fn restyle_macos_caption(window: &tauri::Window) {
    restyle_macos_caption_now(window);
    // AppKit resets the overlay bar after the last Resized event of a drag.
    // Re-pin once the live-resize has actually ended.
    use std::sync::atomic::Ordering;
    let gen = MACOS_CAPTION_PIN_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    let window = window.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(48)).await;
        if MACOS_CAPTION_PIN_GEN.load(Ordering::Relaxed) != gen {
            return;
        }
        let posted = window.clone();
        let _ = window.run_on_main_thread(move || restyle_macos_caption_now(&posted));
    });
}

#[cfg(target_os = "macos")]
fn restyle_macos_ns_handle(window: &tauri::WebviewWindow) {
    let Ok(ptr) = window.ns_window() else {
        return;
    };
    restyle_macos_ns_window(ptr);
}

/// AppKit rebuilds the overlay titlebar after the first display and stomps
/// the frames we set in `style_window`. Re-pin after layout has settled —
/// the same pass that a manual resize already triggered.
#[cfg(target_os = "macos")]
fn schedule_macos_caption(window: &tauri::WebviewWindow) {
    let window = window.clone();
    tauri::async_runtime::spawn(async move {
        for delay_ms in [0_u64, 16, 64, 250] {
            if delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
            let posted = window.clone();
            let _ = window.run_on_main_thread(move || restyle_macos_ns_handle(&posted));
        }
    });
}

/// Unsupported WebKit preference keys raise NSUnknownKeyException during Tauri setup.
#[cfg(target_os = "macos")]
fn enable_macos_media_capture(view: &objc2_app_kit::NSView) {
    use objc2::msg_send;
    use objc2::runtime::{NSObjectProtocol, Sel};

    if view.respondsToSelector(Sel::register(c"_setMediaCaptureEnabled:")) {
        // SAFETY: The live WKWebView implements this BOOL setter on this OS.
        let _: () = unsafe { msg_send![view, _setMediaCaptureEnabled: true] };
    }
}

/// Clip the content view to the same radius the OS draws so the rounded shape
/// stays crisp and anti-aliased over the desktop.
#[cfg(target_os = "macos")]
fn style_window(window: &tauri::WebviewWindow) {
    use objc2_app_kit::{NSColor, NSWindow};

    let _ = window.with_webview(|webview| {
        let ptr = webview.inner();
        if ptr.is_null() {
            return;
        }
        // SAFETY: Tauri's macOS PlatformWebview::inner is the live WKWebView.
        let view = unsafe { &*ptr.cast::<objc2_app_kit::NSView>() };
        enable_macos_media_capture(view);
    });

    let Ok(ptr) = window.ns_window() else { return };
    // SAFETY: Tauri returns the live NSWindow owned by this webview and setup
    // runs on the main thread, which NSWindow requires.
    let ns_window: &NSWindow = unsafe { &*ptr.cast::<NSWindow>() };
    install_macos_titlebar_double_click_fill(ns_window);
    schedule_macos_caption(window);

    let radius = chrome_corner_radius(window);
    if radius <= 0.0 {
        return;
    }

    // Let the desktop show through the rounded corners while keeping the
    // native window shadow.
    ns_window.setOpaque(false);
    ns_window.setBackgroundColor(Some(&NSColor::clearColor()));
    ns_window.setHasShadow(true);

    if let Some(view) = ns_window.contentView() {
        clip_macos_view(&view, radius);
        // WKWebView is a direct subview and composites out-of-process; clip it
        // too, but do not recurse into its internals.
        for sub in view.subviews().iter() {
            clip_macos_view(&sub, radius);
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
    /// macOS Overlay title bar draws close/min/zoom; skip the HTML caption.
    native_caption_buttons: bool,
}

#[tauri::command]
fn window_chrome(window: tauri::WebviewWindow) -> WindowChrome {
    WindowChrome {
        radius: chrome_corner_radius(&window),
        square_when_maximized: cfg!(windows),
        native_caption_buttons: cfg!(target_os = "macos"),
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

/// Dev-only bridge from the Windows console Ctrl+C event to the desktop app's
/// normal exit path. The GUI subsystem binary has no console, so it only
/// attaches when the launcher injected the marker for `tauri dev`.
#[cfg(windows)]
mod windows_dev_console {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;

    use tauri::AppHandle;
    use windows::core::BOOL;
    use windows::Win32::System::Console::{
        AttachConsole, FreeConsole, SetConsoleCtrlHandler, ATTACH_PARENT_PROCESS, CTRL_BREAK_EVENT,
        CTRL_C_EVENT,
    };

    const ENV_MARKER: &str = "XGRASS_WINDOWS_DEV_CONSOLE";

    static APP: OnceLock<AppHandle> = OnceLock::new();
    static ATTACHED: AtomicBool = AtomicBool::new(false);
    static EXIT_REQUESTED: AtomicBool = AtomicBool::new(false);
    static EXIT_DISPATCHED: AtomicBool = AtomicBool::new(false);

    fn request_exit(app: &AppHandle) {
        if EXIT_DISPATCHED
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        // Console handlers run off the event loop; post the same tray-quit path
        // onto the main thread so `RunEvent::Exit` still stops the sidecar.
        let posted = app.clone();
        if posted
            .run_on_main_thread({
                let posted = posted.clone();
                move || posted.exit(0)
            })
            .is_err()
        {
            app.exit(0);
        }
    }

    unsafe extern "system" fn on_ctrl(event: u32) -> BOOL {
        if event != CTRL_C_EVENT && event != CTRL_BREAK_EVENT {
            return BOOL(0);
        }
        let first = EXIT_REQUESTED
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok();
        if first {
            if let Some(app) = APP.get() {
                let app = app.clone();
                let _ = std::thread::Builder::new()
                    .name("xgrass-windows-dev-exit".into())
                    .spawn(move || request_exit(&app));
            }
            // First Ctrl+C: keep this process alive so `RunEvent::Exit` can
            // stop the sidecar. Do not FreeConsole here — detaching inside
            // the handler can swallow the interrupt for the Node launcher.
            return BOOL(1);
        }
        // Second Ctrl+C: let Windows terminate us instead of ignoring it.
        BOOL(0)
    }

    /// Attach to the launching terminal before the event loop and windows are
    /// created, so an interrupt during startup is never missed.
    pub fn attach() -> bool {
        if ATTACHED.load(Ordering::SeqCst) {
            return true;
        }
        if std::env::var(ENV_MARKER).as_deref() != Ok("1") {
            return false;
        }
        // Attach only to the launching terminal; never allocate a new console
        // window. Without a parent console startup simply continues normally.
        if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_err() {
            return false;
        }
        // GUI-subsystem processes ignore Ctrl+C until processed-input is restored.
        let _ = unsafe { SetConsoleCtrlHandler(None, false) };
        if unsafe { SetConsoleCtrlHandler(Some(on_ctrl), true) }.is_err() {
            unsafe {
                let _ = FreeConsole();
            }
            return false;
        }
        ATTACHED.store(true, Ordering::SeqCst);
        true
    }

    /// Bind the Tauri handle once it exists; deliver an interrupt that arrived
    /// before the handle was available.
    pub fn bind(app: &AppHandle) {
        if EXIT_REQUESTED.load(Ordering::SeqCst) {
            let _ = APP.set(app.clone());
            request_exit(app);
            return;
        }
        if !ATTACHED.load(Ordering::SeqCst) && !attach() {
            return;
        }
        let _ = APP.set(app.clone());
        if EXIT_REQUESTED.load(Ordering::SeqCst) {
            request_exit(app);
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

fn notify_round_done(app: &tauri::AppHandle, pending: Option<PendingNotice>) {
    let english = crate::desktop_prefs::get_pref(app, "locale")
        .is_some_and(|locale| locale.to_ascii_lowercase().starts_with("en"));
    let title = "Xgrass Chat";
    let body = notice_body(english, pending);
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
    let generation = {
        let mut state = activity.lock().unwrap_or_else(|error| error.into_inner());
        apply_activity_event(&mut state, event)
    };
    let Some(generation) = generation else {
        return;
    };
    let app = app.clone();
    let activity = Arc::clone(activity);
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(NOTIFY_QUIET_MS)).await;
        if !window_needs_attention(&app) {
            return;
        }
        let pending = {
            let mut state = activity.lock().unwrap_or_else(|error| error.into_inner());
            if !state.is_idle(generation) {
                return;
            }
            state.take_pending()
        };
        notify_round_done(&app, pending);
    });
}

fn main() {
    #[cfg(windows)]
    windows_dev_console::attach();
    tauri::Builder::default()
        // Must be registered first: the second launch hands its arguments to
        // this callback and then exits, so the existing process can surface
        // the window it hid in the tray.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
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
            if ctx.webview_label() != screenshot::WINDOW_LABEL {
                return tauri::http::Response::builder()
                    .status(tauri::http::StatusCode::FORBIDDEN)
                    .body(Vec::new())
                    .unwrap();
            }
            screenshot::protocol_response(ctx.app_handle(), &request)
        })
        .register_uri_scheme_protocol(cua_preview::PROTOCOL, |ctx, request| {
            if ctx.webview_label() != "main" {
                return tauri::http::Response::builder()
                    .status(tauri::http::StatusCode::FORBIDDEN)
                    .body(Vec::new())
                    .unwrap();
            }
            let manager = ctx.app_handle().state::<cua_preview::CuaPreviewManager>();
            cua_preview::protocol_response(&manager, &request)
        })
        .setup(|app| {
            #[cfg(windows)]
            windows_dev_console::bind(app.handle());
            let exe_name = std::env::current_exe()
                .ok()
                .and_then(|path| {
                    path.file_name()
                        .map(|name| name.to_string_lossy().to_string())
                })
                .unwrap_or_else(|| "unknown".to_string());
            diagnostics::log_session_event(
                app.handle(),
                &json!({
                    "op": "app",
                    "stage": "start",
                    "build": if tauri::is_dev() { "dev" } else { "release" },
                    "arch": std::env::consts::ARCH,
                    "os": std::env::consts::OS,
                    "exe": exe_name,
                }),
            );
            let prefs_dir = app
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("xgrass-chat"));
            let _ = std::fs::create_dir_all(&prefs_dir);
            let preview = cua_preview::init(app.handle().clone());
            app.manage(preview.manager.clone());
            let sidecar = Arc::new(SidecarManager::new(app.handle().clone()));
            sidecar.set_preview_pipe(preview.pipe_path);
            let _ = tauri::async_runtime::block_on(sidecar.start_initial());
            app.manage(sidecar.clone());
            app.manage(app_proxy::AppProxyManager::default());
            app.manage(AppState {
                prefs_dir,
                sidecar: sidecar.clone(),
                tray: std::sync::Mutex::new(None),
            });
            // The overlay and its hotkey need local preferences (seeded once
            // from the sidecar settings on upgrade), so this runs after the
            // sidecar manager is managed.
            app.manage(screenshot::ScreenshotState::default());
            app.manage(dictation::Dictation::default());
            app.manage(tts_out::TtsOut::default());
            screenshot::init(app.handle());
            #[cfg(windows)]
            protect_host_integrity(app.handle());
            let window = create_main_window(app)?;
            tts_out::watch_system(app.handle());
            // Tray before native chrome: pinning the overlay titlebar can
            // re-enter AppKit layout on this thread and would otherwise leave
            // the app with no status item.
            if let Err(error) = setup_tray(app.handle()) {
                tray_log(
                    app.handle(),
                    &format!("setup_tray during setup failed: {error}"),
                );
            }
            style_window(&window);
            let activity = Arc::new(std::sync::Mutex::new(ActivityTracker::default()));
            spawn_activity_stream(app.handle().clone(), sidecar, activity);
            if let Err(error) = lan::start_relay(app.handle().clone()) {
                eprintln!("lan relay start failed: {error}");
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window hides it in the tray. Left-click the tray
            // icon (or the menu item) to show it again; use the tray menu to quit.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    match window.hide() {
                        Ok(()) => hide_dock(window.app_handle()),
                        Err(error) => tray_log(
                            window.app_handle(),
                            &format!("hide main window failed: {error}"),
                        ),
                    }
                } else if window.label() == screenshot::WINDOW_LABEL {
                    api.prevent_close();
                    screenshot::cancel(window.app_handle());
                }
            }
            if window.label() == "main" {
                if let tauri::WindowEvent::Focused(true) = event {
                    clear_unread(window.app_handle());
                }
                if let tauri::WindowEvent::Destroyed = event {
                    app_proxy::clear_all_from_app(window.app_handle());
                }
                #[cfg(target_os = "macos")]
                match event {
                    tauri::WindowEvent::Resized(_)
                    | tauri::WindowEvent::ScaleFactorChanged { .. }
                    | tauri::WindowEvent::ThemeChanged(_) => {
                        restyle_macos_caption(window);
                    }
                    _ => {}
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
            chat_read_file,
            chat_stat_file,
            chat_open_url,
            desktop_open_path,
            desktop_open_bytes,
            desktop_reveal_path,
            desktop_open_directory,
            desktop_pref_get,
            desktop_pref_set,
            desktop_server_url_pref_get,
            session_diag_log,
            secure_store::secure_store_get,
            secure_store::secure_store_set,
            secure_store::secure_store_delete,
            sidecar_info,
            sidecar_restart,
            lan::lan_discover,
            lan::lan_verify,
            lan::lan_probe,
            lan::lan_relay_origin,
            app_proxy::app_proxy_create,
            app_proxy::app_proxy_release,
            app_proxy::app_proxy_clear,
            chat_autostart_enabled,
            chat_set_autostart,
            window_chrome,
            desktop_toggle_zoom_fill,
            screenshot::start_screenshot,
            screenshot::get_screenshot_shortcut,
            screenshot::suspend_screenshot_shortcut,
            screenshot::resume_screenshot_shortcut,
            screenshot::set_screenshot_shortcut,
            screenshot::screenshot_frame,
            screenshot::finish_screenshot,
            screenshot::take_screenshot_crop,
            screenshot::save_screenshot,
            screenshot::cancel_screenshot,
            dictation::dictation_start,
            dictation::dictation_take,
            dictation::dictation_stop,
            dictation::dictation_cancel,
            tts_out::tts_interrupts,
            tts_out::tts_play,
            tts_out::tts_enqueue,
            tts_out::tts_finish,
            tts_out::tts_stop,
            cua_preview::cua_preview_list,
            cua_preview::cua_preview_close,
            cua_preview::cua_preview_retry,
            cua_preview::cua_preview_set_visible,
            cua_preview::cua_preview_set_size
        ])
        .build(tauri::generate_context!())
        .expect("error while building Xgrass Chat")
        .run(|app, event| match event {
            tauri::RunEvent::Ready => {
                #[cfg(target_os = "macos")]
                if let Some(window) = app.get_webview_window("main") {
                    restyle_macos_ns_handle(&window);
                }
                if let Err(error) = setup_tray(app) {
                    tray_log(app, &format!("failed to create tray icon: {error}"));
                }
            }
            tauri::RunEvent::Exit => {
                app_proxy::clear_all_from_app(app);
                if let Some(manager) = app.try_state::<cua_preview::CuaPreviewManager>() {
                    tauri::async_runtime::block_on(manager.reset_session());
                }
                // Gracefully stop only the sidecar child this process started;
                // never touch a manually started instance.
                let sidecar = app.state::<AppState>().sidecar.clone();
                tauri::async_runtime::block_on(sidecar.shutdown());
                #[cfg(windows)]
                windows_tray::remove();
            }
            _ => {}
        });
}

#[cfg(test)]
mod tests {
    use super::{desktop_open_url_href, safe_open_file_name, WEBVIEW_LINK_NEW_TAB_SCRIPT};

    #[test]
    fn open_names_keep_the_extension_and_drop_path_segments() {
        assert_eq!(safe_open_file_name("preview.svg"), "preview.svg");
        assert_eq!(safe_open_file_name(r"C:\work\a.html"), "a.html");
        assert_eq!(safe_open_file_name("../evil.txt"), "evil.txt");
        assert_eq!(safe_open_file_name("a:b?.svg"), "a_b_.svg");
        assert_eq!(safe_open_file_name("   "), "preview");
        assert_eq!(safe_open_file_name("."), "preview");
    }

    #[test]
    fn desktop_open_url_only_accepts_http_s() {
        assert_eq!(
            desktop_open_url_href(
                &url::Url::parse("https://search.bilibili.com/all?keyword=x").unwrap()
            ),
            Some("https://search.bilibili.com/all?keyword=x")
        );
        assert_eq!(
            desktop_open_url_href(&url::Url::parse("http://127.0.0.1:3000/path").unwrap()),
            Some("http://127.0.0.1:3000/path")
        );
        assert_eq!(
            desktop_open_url_href(&url::Url::parse("javascript:alert(1)").unwrap()),
            None
        );
        assert_eq!(
            desktop_open_url_href(&url::Url::parse("about:blank").unwrap()),
            None
        );
        assert_eq!(
            desktop_open_url_href(&url::Url::parse("file:///tmp/x").unwrap()),
            None
        );
    }

    #[test]
    fn webview_link_script_skips_host_ui_and_opens_http_links() {
        assert!(WEBVIEW_LINK_NEW_TAB_SCRIPT.contains("window.top === window"));
        assert!(WEBVIEW_LINK_NEW_TAB_SCRIPT.contains("/apps/"));
        assert!(WEBVIEW_LINK_NEW_TAB_SCRIPT.contains("window.open(url.href, '_blank', 'noopener')"));
        assert!(WEBVIEW_LINK_NEW_TAB_SCRIPT.contains("__xgrassLinkNewTab"));
    }
}
