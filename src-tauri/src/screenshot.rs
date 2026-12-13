//! WeChat-style screenshot: global hotkey, frozen desktop frame, a full-screen
//! overlay window with drawing tools, then clipboard + composer attachment.
//!
//! The frame is captured and composited in Rust (one bitmap for the whole
//! virtual desktop) and streamed to the overlay as raw PNG bytes. The overlay
//! is created hidden at startup so a hotkey press only has to position, show
//! and hand over the image instead of booting a second WebView2.
//!
//! The overlay is desktop-only; the browser shell never creates it. Unlike the
//! notes port, the accelerator lives in the chat SQLite settings
//! (`screenshotShortcut`) instead of a standalone JSON file.

use std::{
    borrow::Cow,
    io::Cursor,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

use base64::Engine as _;
use serde::Serialize;
use tauri::{
    ipc::{InvokeBody, Request, Response},
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl,
    WebviewWindowBuilder,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use xgrass_core::{ChatService, DEFAULT_SCREENSHOT_SHORTCUT};

pub const WINDOW_LABEL: &str = "screenshot";
/// Emitted after the overlay has a fresh frame waiting in [`ScreenshotState`].
const READY_EVENT: &str = "screenshot-ready";
/// Emitted to the main window after the crop is copied to the clipboard.
const CAPTURED_EVENT: &str = "screenshot-captured";
/// Emitted when "save as" fails after the dialog closed.
const SAVE_ERROR_EVENT: &str = "screenshot-save-error";

/// Escape must close the overlay even when the page failed to load and its
/// React handlers never mounted, otherwise a full-screen always-on-top window
/// would swallow the desktop. Alt+F4 hits `CloseRequested` and is handled in
/// `main` instead of being disabled.
const INIT_SCRIPT: &str = r#"
  window.__XGRASS_SCREENSHOT = true;
  window.addEventListener('keydown', function (event) {
    if (event.key !== 'Escape') return;
    // The overlay sets this once React is alive; it owns Escape (text input
    // first, then cancel), so this is only the failed-page safety net.
    if (window.__XGRASS_SCREENSHOT_READY) return;
    try {
      if (window.__TAURI_INTERNALS__) {
        window.__TAURI_INTERNALS__.invoke('cancel_screenshot');
      }
    } catch (error) {}
  }, true);
"#;

/// The frozen desktop: one PNG for the whole virtual screen plus the monitors
/// inside it, all in physical pixels relative to the combined bitmap.
#[derive(Debug, Clone)]
struct Captured {
    png: Vec<u8>,
    info: FrameInfo,
    origin: (i32, i32),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameInfo {
    pub width: u32,
    pub height: u32,
    pub monitors: Vec<MonitorInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorInfo {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

/// In-memory screenshot state. The persisted accelerator lives in the chat
/// settings database, so nothing here touches the filesystem.
pub struct ScreenshotState {
    /// The accelerator that should be registered, as stored in settings.
    shortcut: Mutex<String>,
    /// The accelerator currently registered with the OS, if any. Recording a
    /// new shortcut suspends it first so the old hotkey cannot fire.
    registered: Mutex<Option<String>>,
    frame: Mutex<Option<Captured>>,
    /// True from the moment a capture starts until the overlay hides again.
    active: AtomicBool,
}

impl Default for ScreenshotState {
    fn default() -> Self {
        Self {
            shortcut: Mutex::new(DEFAULT_SCREENSHOT_SHORTCUT.to_string()),
            registered: Mutex::new(None),
            frame: Mutex::new(None),
            active: AtomicBool::new(false),
        }
    }
}

/// Read the persisted accelerator from the chat service that was managed just
/// before this runs, then normalize it.
fn stored_shortcut(app: &AppHandle) -> String {
    app.try_state::<crate::AppState>()
        .and_then(|state| {
            state
                .service
                .settings()
                .get("screenshotShortcut")
                .and_then(|value| value.as_str())
                .map(str::to_string)
        })
        .and_then(|raw| canonical_shortcut(&raw))
        .unwrap_or_else(|| DEFAULT_SCREENSHOT_SHORTCUT.to_string())
}

/// Create the hidden overlay window and register the stored hotkey.
pub fn init(app: &AppHandle) {
    match create_window(app) {
        Ok(window) => {
            let _ = window.hide();
        }
        Err(error) => eprintln!("screenshot: cannot pre-create the overlay: {error}"),
    }

    let state = app.state::<ScreenshotState>();
    let shortcut = stored_shortcut(app);
    *lock(&state.shortcut) = shortcut.clone();
    match register(app, &shortcut) {
        Ok(()) => {
            *lock(&state.registered) = Some(shortcut.clone());
            eprintln!("screenshot: shortcut registered: {shortcut}");
        }
        Err(error) => eprintln!("screenshot: cannot register shortcut {shortcut}: {error}"),
    }
}

fn create_window(app: &AppHandle) -> tauri::Result<tauri::WebviewWindow> {
    // `App` resolves to the Vite dev server under `tauri dev` and to the
    // bundled asset directory in a release build.
    WebviewWindowBuilder::new(app, WINDOW_LABEL, WebviewUrl::App("screenshot.html".into()))
        .title("截图")
        .inner_size(480.0, 320.0)
        .decorations(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .shadow(false)
        .always_on_top(true)
        .visible(false)
        .focused(false)
        .initialization_script(INIT_SCRIPT)
        .build()
}

/// Capture the desktop, then show the overlay on top of the frozen frame.
pub fn start(app: &AppHandle) {
    let state = app.state::<ScreenshotState>();
    if state.active.swap(true, Ordering::SeqCst) {
        eprintln!("screenshot: overlay is already open, ignoring request");
        return;
    }

    let app = app.clone();
    // Capturing and PNG-encoding a 4K desktop takes a few hundred ms; keep the
    // tray icon and the shortcut thread responsive.
    std::thread::spawn(move || {
        let state = app.state::<ScreenshotState>();
        let started = std::time::Instant::now();
        let captured = match capture_virtual_desktop() {
            Ok(captured) => captured,
            Err(error) => {
                eprintln!("screenshot: capture failed: {error}");
                state.active.store(false, Ordering::SeqCst);
                return;
            }
        };
        eprintln!(
            "screenshot: captured in {:?} ({} bytes png)",
            started.elapsed(),
            captured.png.len()
        );
        show_overlay(&app, &state, captured);
    });
}

fn ensure_window(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
        return Some(window);
    }
    match create_window(app) {
        Ok(window) => {
            let _ = window.hide();
            Some(window)
        }
        Err(error) => {
            eprintln!("screenshot: cannot create the overlay: {error}");
            None
        }
    }
}

fn show_overlay(app: &AppHandle, state: &ScreenshotState, captured: Captured) {
    let Some(window) = ensure_window(app) else {
        state.active.store(false, Ordering::SeqCst);
        return;
    };

    // Cover exactly the captured desktop so the frame lines up with the screen.
    let width = captured.info.width;
    let height = captured.info.height;
    let origin = captured.origin;
    let _ = window.set_position(PhysicalPosition::new(origin.0, origin.1));
    let _ = window.set_size(PhysicalSize::new(width, height));
    let _ = window.set_always_on_top(true);
    *lock(&state.frame) = Some(captured);

    let _ = window.show();
    let _ = window.set_focus();
    // Showing the window on another monitor makes Windows re-suggest a size for
    // the new DPI; put the captured geometry back afterwards.
    refit(app);
    eprintln!(
        "screenshot: overlay shown {width}x{height} at {},{}",
        origin.0, origin.1
    );
    // The frame is already in state; the event only tells the overlay to fetch it.
    let _ = window.emit(READY_EVENT, ());
}

/// Re-apply the captured desktop geometry after a DPI / resize event.
pub fn refit(app: &AppHandle) {
    let Some(window) = app.get_webview_window(WINDOW_LABEL) else {
        return;
    };
    let state = app.state::<ScreenshotState>();
    let captured = {
        let frame = lock(&state.frame);
        frame
            .as_ref()
            .map(|captured| (captured.info.width, captured.info.height, captured.origin))
    };
    let Some((width, height, origin)) = captured else {
        return;
    };

    let size_matches = window
        .inner_size()
        .map(|size| size.width == width && size.height == height)
        .unwrap_or(false);
    if !size_matches {
        let _ = window.set_size(PhysicalSize::new(width, height));
    }

    let position_matches = window
        .outer_position()
        .map(|position| position.x == origin.0 && position.y == origin.1)
        .unwrap_or(true);
    if !position_matches {
        let _ = window.set_position(PhysicalPosition::new(origin.0, origin.1));
    }
}

/// Hide the overlay and drop the frozen frame.
pub fn cancel(app: &AppHandle) {
    let state = app.state::<ScreenshotState>();
    if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
        let _ = window.hide();
    }
    state.active.store(false, Ordering::SeqCst);
    *lock(&state.frame) = None;
}

fn capture_virtual_desktop() -> Result<Captured, String> {
    struct Shot {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        scale: f32,
        image: image::RgbaImage,
    }

    let monitors = xcap::Monitor::all().map_err(|error| format!("无法读取显示器：{error}"))?;
    let mut shots = Vec::with_capacity(monitors.len());
    for monitor in monitors {
        let x = monitor
            .x()
            .map_err(|error| format!("无法读取显示器位置：{error}"))?;
        let y = monitor
            .y()
            .map_err(|error| format!("无法读取显示器位置：{error}"))?;
        let width = monitor
            .width()
            .map_err(|error| format!("无法读取显示器尺寸：{error}"))?;
        let height = monitor
            .height()
            .map_err(|error| format!("无法读取显示器尺寸：{error}"))?;
        if width == 0 || height == 0 {
            continue;
        }
        let image = monitor
            .capture_image()
            .map_err(|error| format!("无法截取显示器：{error}"))?;
        // Some drivers report a slightly different buffer size than the mode;
        // stretch it so the composite lines up with the monitor rectangles.
        let image = if image.width() != width || image.height() != height {
            image::imageops::resize(&image, width, height, image::imageops::FilterType::Triangle)
        } else {
            image
        };
        let scale = monitor.scale_factor().unwrap_or(1.0);
        shots.push(Shot {
            x,
            y,
            width,
            height,
            scale,
            image,
        });
    }

    let (Some(min_x), Some(min_y), Some(max_x), Some(max_y)) = (
        shots.iter().map(|shot| shot.x).min(),
        shots.iter().map(|shot| shot.y).min(),
        shots.iter().map(|shot| shot.x + shot.width as i32).max(),
        shots.iter().map(|shot| shot.y + shot.height as i32).max(),
    ) else {
        return Err("没有可用的显示器".into());
    };

    let width = (max_x - min_x).max(1) as u32;
    let height = (max_y - min_y).max(1) as u32;
    let mut canvas = image::RgbaImage::new(width, height);
    for shot in &shots {
        image::imageops::replace(
            &mut canvas,
            &shot.image,
            (shot.x - min_x) as i64,
            (shot.y - min_y) as i64,
        );
    }

    let mut png = Vec::new();
    // `Fast` keeps the hotkey-to-overlay latency low; the frame is transient and
    // never touches disk, so a slightly larger PNG is a good trade.
    let encoder = image::codecs::png::PngEncoder::new_with_quality(
        Cursor::new(&mut png),
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Adaptive,
    );
    image::DynamicImage::ImageRgba8(canvas)
        .write_with_encoder(encoder)
        .map_err(|error| format!("无法编码截图：{error}"))?;

    let info = FrameInfo {
        width,
        height,
        monitors: shots
            .iter()
            .map(|shot| MonitorInfo {
                x: shot.x - min_x,
                y: shot.y - min_y,
                width: shot.width,
                height: shot.height,
                scale: shot.scale,
            })
            .collect(),
    };

    Ok(Captured {
        png,
        info,
        origin: (min_x, min_y),
    })
}

/// Tray menu entry; shares the capture path with the global hotkey.
#[tauri::command]
pub fn start_screenshot(app: AppHandle) {
    start(&app);
}

#[tauri::command]
pub fn get_screenshot_shortcut(state: State<'_, ScreenshotState>) -> String {
    lock(&state.shortcut).clone()
}

/// Stop listening for the hotkey while the settings dialog records a new one.
#[tauri::command]
pub fn suspend_screenshot_shortcut(app: AppHandle, state: State<'_, ScreenshotState>) {
    unregister_current(&app, &state);
}

/// Re-arm the stored hotkey after recording ends (or fails).
#[tauri::command]
pub fn resume_screenshot_shortcut(app: AppHandle, state: State<'_, ScreenshotState>) {
    ensure_registered(&app, &state);
}

/// Validate, register and persist a new hotkey. On failure the previous one is
/// restored so the app never ends up without a screenshot shortcut.
#[tauri::command]
pub fn set_screenshot_shortcut(
    app: AppHandle,
    state: State<'_, ScreenshotState>,
    shortcut: String,
) -> Result<String, String> {
    let next =
        canonical_shortcut(&shortcut).ok_or_else(|| "快捷键需要修饰键和一个主键".to_string())?;
    let previous = lock(&state.shortcut).clone();

    unregister_current(&app, &state);
    if let Err(error) = register(&app, &next) {
        if register(&app, &previous).is_ok() {
            *lock(&state.registered) = Some(previous);
        }
        return Err(error);
    }

    if let Err(error) = persist_shortcut(&app, &next) {
        // The OS accepted the combination but settings could not store it;
        // fall back to the previous hotkey so both sides stay in sync.
        let _ = app.global_shortcut().unregister(next.as_str());
        if register(&app, &previous).is_ok() {
            *lock(&state.registered) = Some(previous);
        }
        return Err(error);
    }

    *lock(&state.registered) = Some(next.clone());
    *lock(&state.shortcut) = next.clone();
    Ok(next)
}

/// Write the accelerator through the same appearance pipeline as the rest of
/// the desktop preferences, so SQLite is the only source of truth.
fn persist_shortcut(app: &AppHandle, shortcut: &str) -> Result<(), String> {
    let service: Option<Arc<ChatService>> = app
        .try_state::<crate::AppState>()
        .map(|state| state.service.clone());
    let Some(service) = service else {
        return Err("聊天服务尚未就绪".into());
    };
    service
        .save_appearance(
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(shortcut.to_string()),
        )
        .map(|_| ())
}

#[tauri::command]
pub fn screenshot_frame(state: State<'_, ScreenshotState>) -> Result<FrameInfo, String> {
    lock(&state.frame)
        .as_ref()
        .map(|captured| captured.info.clone())
        .ok_or_else(|| "没有可用的截图".to_string())
}

/// The frozen frame as raw PNG bytes; the overlay turns them into an ImageBitmap.
#[tauri::command]
pub fn screenshot_image(state: State<'_, ScreenshotState>) -> Result<Response, String> {
    let png = lock(&state.frame)
        .as_ref()
        .map(|captured| captured.png.clone())
        .ok_or_else(|| "没有可用的截图".to_string())?;
    Ok(Response::new(png))
}

/// Copy the annotated crop to the clipboard, attach it to the composer and
/// bring the main window back.
#[tauri::command]
pub fn finish_screenshot(app: AppHandle, request: Request<'_>) -> Result<(), String> {
    let png = raw_body(&request)?;
    let image = image::load_from_memory(png).map_err(|error| format!("无法读取截图：{error}"))?;
    let rgba = image.to_rgba8();
    let mut clipboard =
        arboard::Clipboard::new().map_err(|error| format!("无法访问剪贴板：{error}"))?;
    clipboard
        .set_image(arboard::ImageData {
            width: rgba.width() as usize,
            height: rgba.height() as usize,
            bytes: Cow::Owned(rgba.into_raw()),
        })
        .map_err(|error| format!("无法写入剪贴板：{error}"))?;
    drop(clipboard);

    // The timestamped name keeps two captures from looking like the same
    // attachment to the composer's name+size de-duplication.
    let name = format!("screenshot-{}.png", file_stamp());
    let data = base64::engine::general_purpose::STANDARD.encode(png);
    let _ = app.emit_to(
        "main",
        CAPTURED_EVENT,
        serde_json::json!({ "name": name, "data": data }),
    );
    cancel(&app);
    crate::show_main_window(&app);
    Ok(())
}

#[tauri::command]
pub fn save_screenshot(app: AppHandle, request: Request<'_>) -> Result<(), String> {
    let png = raw_body(&request)?.to_vec();
    let window = app.get_webview_window(WINDOW_LABEL);

    let mut dialog = app
        .dialog()
        .file()
        .set_title("保存截图")
        .add_filter("PNG", &["png"])
        .set_file_name(format!("screenshot-{}.png", file_stamp()));
    if let Some(window) = window.as_ref() {
        dialog = dialog.set_parent(window);
    }

    let handle = app.clone();
    dialog.save_file(move |path| {
        let Some(path) = path else {
            return;
        };
        let Ok(path) = path.into_path() else {
            return;
        };
        if let Err(error) = std::fs::write(&path, &png) {
            eprintln!("screenshot: cannot save to {}: {error}", path.display());
            let _ = handle.emit(SAVE_ERROR_EVENT, format!("无法保存截图：{error}"));
            return;
        }
        cancel(&handle);
    });
    Ok(())
}

#[tauri::command]
pub fn cancel_screenshot(app: AppHandle) {
    cancel(&app);
}

fn raw_body<'a>(request: &'a Request<'_>) -> Result<&'a [u8], String> {
    match request.body() {
        InvokeBody::Raw(bytes) if !bytes.is_empty() => Ok(bytes),
        _ => Err("截图数据为空".into()),
    }
}

fn register(app: &AppHandle, shortcut: &str) -> Result<(), String> {
    app.global_shortcut()
        .on_shortcut(shortcut, |app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                start(app);
            }
        })
        .map_err(|error| error.to_string())
}

fn unregister_current(app: &AppHandle, state: &ScreenshotState) {
    let current = lock(&state.registered).take();
    if let Some(current) = current {
        // The OS may have dropped it (session unlock, another app grabbing it),
        // so a failed unregister is not an error.
        let _ = app.global_shortcut().unregister(current.as_str());
    }
}

fn ensure_registered(app: &AppHandle, state: &ScreenshotState) {
    let mut registered = lock(&state.registered);
    if registered.is_some() {
        return;
    }
    let shortcut = lock(&state.shortcut).clone();
    match register(app, &shortcut) {
        Ok(()) => *registered = Some(shortcut),
        Err(error) => eprintln!("screenshot: cannot register shortcut {shortcut}: {error}"),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Turn user input such as `ctrl + alt + a` into the canonical accelerator the
/// global-shortcut parser and the settings UI agree on (`Control+Alt+A`).
/// Returns `None` for unusable combinations, including a bare key: a
/// modifier-less global hotkey would swallow normal typing.
pub fn canonical_shortcut(raw: &str) -> Option<String> {
    let mut modifiers: Vec<&'static str> = Vec::new();
    let mut key: Option<String> = None;

    for token in raw.split('+') {
        let token = token.trim();
        if token.is_empty() {
            return None;
        }
        if let Some(modifier) = modifier_name(token) {
            if !modifiers.contains(&modifier) {
                modifiers.push(modifier);
            }
            continue;
        }
        if key.is_some() {
            return None;
        }
        key = Some(canonical_key(token)?);
    }

    if modifiers.is_empty() {
        return None;
    }

    let mut parts: Vec<&str> = ["Control", "Alt", "Shift", "Super"]
        .into_iter()
        .filter(|name| modifiers.contains(name))
        .collect();
    let key = key?;
    parts.push(&key);
    Some(parts.join("+"))
}

fn modifier_name(token: &str) -> Option<&'static str> {
    match token.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => Some("Control"),
        "alt" | "option" => Some("Alt"),
        "shift" => Some("Shift"),
        "super" | "meta" | "win" | "cmd" | "command" => Some("Super"),
        "commandorcontrol" | "commandorctrl" | "cmdorctrl" | "cmdorcontrol" => {
            Some(if cfg!(target_os = "macos") {
                "Super"
            } else {
                "Control"
            })
        }
        _ => None,
    }
}

fn canonical_key(token: &str) -> Option<String> {
    let upper = token.to_ascii_uppercase();

    if upper.chars().count() == 1 {
        let ch = upper.chars().next()?;
        if ch.is_ascii_alphanumeric() {
            return Some(upper);
        }
        if "`\\[]-=,./;'".contains(ch) {
            return Some(ch.to_string());
        }
        return None;
    }

    if let Some(rest) = upper.strip_prefix('F') {
        if let Ok(number) = rest.parse::<u8>() {
            if (1..=24).contains(&number) {
                return Some(format!("F{number}"));
            }
        }
    }

    let named = match token.to_ascii_lowercase().as_str() {
        "space" => "Space",
        "enter" | "return" => "Enter",
        "tab" => "Tab",
        "backspace" => "Backspace",
        "delete" | "del" => "Delete",
        "insert" | "ins" => "Insert",
        "home" => "Home",
        "end" => "End",
        "pageup" | "pgup" => "PageUp",
        "pagedown" | "pgdn" => "PageDown",
        "printscreen" | "prtsc" => "PrintScreen",
        "up" | "arrowup" => "Up",
        "down" | "arrowdown" => "Down",
        "left" | "arrowleft" => "Left",
        "right" | "arrowright" => "Right",
        "backquote" => "`",
        "backslash" => "\\",
        "bracketleft" => "[",
        "bracketright" => "]",
        "comma" => ",",
        "equal" => "=",
        "minus" => "-",
        "period" => ".",
        "quote" => "'",
        "semicolon" => ";",
        "slash" => "/",
        _ => return None,
    };
    Some(named.to_string())
}

/// `20261125-041500` (UTC) for the saved file and the composer attachment name.
fn file_stamp() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0);
    let days = seconds.div_euclid(86_400);
    let time = seconds.rem_euclid(86_400);

    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };

    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        time / 3600,
        (time % 3600) / 60,
        time % 60
    )
}

#[cfg(test)]
mod tests {
    use super::{canonical_shortcut, DEFAULT_SCREENSHOT_SHORTCUT};

    #[test]
    fn canonicalizes_modifier_order_and_key_case() {
        assert_eq!(canonical_shortcut("alt+a").as_deref(), Some("Alt+A"));
        assert_eq!(
            canonical_shortcut("alt+shift+a").as_deref(),
            Some("Alt+Shift+A")
        );
        assert_eq!(
            canonical_shortcut("shift + ctrl + s").as_deref(),
            Some("Control+Shift+S")
        );
        assert_eq!(
            canonical_shortcut("win+shift+f5").as_deref(),
            Some("Shift+Super+F5")
        );
        assert_eq!(
            canonical_shortcut("Control+Space").as_deref(),
            Some("Control+Space")
        );
        assert_eq!(canonical_shortcut("Alt+ArrowUp").as_deref(), Some("Alt+Up"));
    }

    #[test]
    fn default_shortcut_is_canonical() {
        assert_eq!(
            canonical_shortcut(DEFAULT_SCREENSHOT_SHORTCUT).as_deref(),
            Some(DEFAULT_SCREENSHOT_SHORTCUT)
        );
    }

    #[test]
    fn rejects_bare_and_malformed_shortcuts() {
        assert_eq!(canonical_shortcut("a"), None);
        assert_eq!(canonical_shortcut("alt+"), None);
        assert_eq!(canonical_shortcut("alt+a+b"), None);
        assert_eq!(canonical_shortcut("alt+shift"), None);
        assert_eq!(canonical_shortcut("alt+esc"), None);
    }
}
