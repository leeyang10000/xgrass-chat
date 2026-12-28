//! WeChat-style screenshot: global hotkey, frozen desktop frame, a full-screen
//! overlay window with drawing tools, then clipboard + composer attachment.
//!
//! Only the monitor under the cursor is captured. On Windows the pixels come
//! from a GDI `BitBlt` into a top-down 32-bit DIB and are wrapped as a BMP. The
//! overlay's webview is transparent and the DIB is blitted straight onto its
//! window before it is shown, so the frozen desktop never has to enter
//! Chromium: the webview only paints the dim mask and the tools above it. The
//! 4K BMP is fetched and decoded lazily, and only when a mosaic stroke needs
//! pixels. Confirm and save send the crop rectangle plus the annotation layer's
//! raw RGBA, and Rust crops the BMP it already holds, so the 33MB frame never
//! crosses the IPC boundary. Off Windows there is no native surface to paint,
//! so the page decodes the BMP served through the custom protocol
//! (`image/bmp`) after the reveal. macOS uses ScreenCaptureKit: the old
//! `CGWindowListCreateImage` path (via xcap) is obsolete there and only
//! returns this process's windows, so the frozen frame would hide the
//! desktop and every other app.
//!
//! The overlay is desktop-only; the browser shell never creates it. The
//! accelerator is a local desktop preference (`desktop_prefs`), never the
//! connected Harness node's settings.

#[cfg(windows)]
use std::sync::OnceLock;
use std::{
    borrow::Cow,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};

use image::{
    codecs::png::{CompressionType, FilterType, PngEncoder},
    ExtendedColorType, ImageEncoder,
};
use serde::Serialize;
use tauri::{
    ipc::{InvokeBody, Request},
    AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
const DEFAULT_SCREENSHOT_SHORTCUT: &str = "Alt+Shift+A";

pub const WINDOW_LABEL: &str = "screenshot";
/// Custom protocol that serves the frozen BMP to the overlay.
pub const PROTOCOL: &str = "screenshot";
/// Emitted after the overlay has a fresh frame waiting in [`ScreenshotState`].
const READY_EVENT: &str = "screenshot-ready";
/// Emitted to the main window after the crop is copied to the clipboard.
const CAPTURED_EVENT: &str = "screenshot-captured";
/// Emitted when "save as" fails after the dialog closed.
const SAVE_ERROR_EVENT: &str = "screenshot-save-error";

/// Fixed-size request body of [`finish_screenshot`] / [`save_screenshot`]:
/// `x`, `y`, `width`, `height` as little-endian `u32`, followed by an optional
/// `width * height * 4` RGBA annotation layer (the page sends no bytes when
/// nothing was drawn).
const CROP_HEADER: usize = 16;

/// Escape must close the overlay even when the page failed to load and its
/// React handlers never mounted, otherwise a full-screen always-on-top window
/// would swallow the desktop. Alt+F4 hits `CloseRequested` and is handled in
/// `main` instead of being disabled.
///
/// `__XGRASS_SCREENSHOT_NATIVE` tells the page whether the frozen desktop is
/// already on the window surface (Windows), in which case its own background
/// must stay transparent and the BMP can wait for mosaic / confirm.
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

/// Handle of the running app, so the overlay's `WM_PAINT` subclass can read the
/// frozen BMP without going through IPC. Set once in [`init`].
#[cfg(windows)]
static OVERLAY_APP: OnceLock<AppHandle> = OnceLock::new();

/// Distinct from the tray subclass id in `main`.
#[cfg(windows)]
const OVERLAY_SUBCLASS_ID: usize = 0x5343;

/// The init script with the platform flag prepended: only Windows paints the
/// frozen desktop onto the window itself. The `ss-native` class and inline
/// transparent background are applied here so they exist before CSS/React boot
/// and cannot flash an opaque backdrop over the GDI frame.
fn init_script() -> String {
    let native = if cfg!(windows) { "true" } else { "false" };
    format!(
        r#"
window.__XGRASS_SCREENSHOT_NATIVE = {native};
if (window.__XGRASS_SCREENSHOT_NATIVE) {{
  document.documentElement.classList.add('ss-native');
  document.documentElement.style.background = 'transparent';
}}
{INIT_SCRIPT}
"#
    )
}

/// The frozen desktop: a BMP for the monitor under the cursor plus the
/// geometry that maps it back to that screen.
#[derive(Debug, Clone)]
struct Captured {
    bmp: Vec<u8>,
    info: FrameInfo,
    origin: (i32, i32),
    /// Overlay window size in the coordinate space [`stage_overlay`] expects:
    /// physical pixels on Windows, logical points on macOS.
    overlay_size: (u32, u32),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameInfo {
    pub width: u32,
    pub height: u32,
    pub monitors: Vec<MonitorInfo>,
    /// Visible top-level windows and child controls on the captured monitor,
    /// used by the overlay's hover-to-select. Empty on Linux.
    pub windows: Vec<WindowRect>,
    /// Cursor on this monitor, in physical pixels relative to its top-left, so
    /// the overlay can highlight a window before the first mousemove.
    pub cursor_x: i32,
    pub cursor_y: i32,
    /// Custom-protocol URL serving [`Captured::bmp`]; carries a generation so
    /// the webview never reuses a cached frame.
    pub url: String,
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

/// A window rectangle in physical pixels relative to the monitor's top-left.
/// `z` is the EnumWindows Z order (0 = frontmost), so a covered window behind
/// another one can never win the hover hit-test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub z: u32,
}

/// A confirmed crop that has been encoded to PNG and is waiting for the main
/// window to collect it. The id is what ties an event to its bytes, so a late
/// collector can never pick up a newer capture.
struct StoredCrop {
    id: String,
    png: Arc<Vec<u8>>,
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
    /// The last confirmed crop, until [`take_screenshot_crop`] collects it (or
    /// the next confirm replaces it).
    crop: Mutex<Option<StoredCrop>>,
    /// When the hotkey fired, for the latency log.
    started: Mutex<Option<std::time::Instant>>,
    /// Bumped for every capture: cache-busts the frame URL and tells an
    /// in-flight decode that its pixels are stale.
    generation: AtomicU64,
    /// Bumped for every confirmed crop so the main window's id never repeats.
    crops: AtomicU64,
    /// True from the moment a capture starts until the overlay hides again.
    active: AtomicBool,
}

impl Default for ScreenshotState {
    fn default() -> Self {
        Self {
            shortcut: Mutex::new(DEFAULT_SCREENSHOT_SHORTCUT.to_string()),
            registered: Mutex::new(None),
            frame: Mutex::new(None),
            crop: Mutex::new(None),
            started: Mutex::new(None),
            generation: AtomicU64::new(0),
            crops: AtomicU64::new(0),
            active: AtomicBool::new(false),
        }
    }
}

/// Read the local desktop accelerator. Missing or invalid prefs fall back to
/// the default; the connected node's settings are never consulted.
fn stored_shortcut(app: &AppHandle) -> String {
    if let Some(raw) = crate::desktop_prefs::screenshot_shortcut(app) {
        if let Some(canonical) = canonical_shortcut(&raw) {
            return canonical;
        }
    }
    DEFAULT_SCREENSHOT_SHORTCUT.to_string()
}

/// Create the hidden overlay window and register the stored hotkey.
pub fn init(app: &AppHandle) {
    #[cfg(windows)]
    {
        let _ = OVERLAY_APP.set(app.clone());
    }
    // Prompt for Screen Recording on the main thread at launch so the first
    // hotkey is not racing the system dialog (and so TCC is already decided
    // before ScreenCaptureKit walks shareable content).
    #[cfg(target_os = "macos")]
    request_screen_capture_access();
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
    #[allow(unused_mut)]
    let mut builder =
        WebviewWindowBuilder::new(app, WINDOW_LABEL, WebviewUrl::App("screenshot.html".into()))
            .title("截图")
            .decorations(false)
            .resizable(false)
            .maximizable(false)
            .minimizable(false)
            .skip_taskbar(true)
            .shadow(false)
            .always_on_top(true)
            .visible_on_all_workspaces(true)
            .visible(false)
            .focused(false)
            .initialization_script(init_script());
    // Windows: `transparent` is what makes wry give the WebView2 controller a
    // transparent background. The window itself is made opaque again right
    // after creation, so the frozen desktop blitted onto it stays visible
    // through the page.
    #[cfg(windows)]
    {
        builder = builder.transparent(true);
    }
    let window = builder.build()?;
    #[cfg(windows)]
    {
        make_window_opaque(&window);
        install_surface_subclass(&window);
    }
    Ok(window)
}

/// Tauri creates a `transparent` window with DWM blur-behind covering the whole
/// client area. That makes every client pixel translucent, including plain GDI
/// pixels whose alpha byte is zero, so a DIB blit would be invisible. Only the
/// webview needs the transparent surface; turning the window back to opaque
/// lets its alpha blend against the frozen frame instead of the desktop.
#[cfg(windows)]
fn make_window_opaque(window: &tauri::WebviewWindow) {
    use windows::Win32::Graphics::Dwm::{DwmEnableBlurBehindWindow, DWM_BB_ENABLE, DWM_BLURBEHIND};

    let Ok(hwnd) = window.hwnd() else { return };
    let attributes = DWM_BLURBEHIND {
        dwFlags: DWM_BB_ENABLE,
        fEnable: false.into(),
        ..Default::default()
    };
    unsafe {
        let _ = DwmEnableBlurBehindWindow(hwnd, &attributes);
    }
}

/// Keep the frozen DIB on the window across `WM_PAINT` / `WM_ERASEBKGND`. A
/// one-shot `SetDIBitsToDevice` before `show()` is wiped by the class brush
/// the moment the window becomes visible, which would leave an empty opaque
/// host behind the transparent WebView2.
#[cfg(windows)]
fn install_surface_subclass(window: &tauri::WebviewWindow) {
    use windows::Win32::UI::Shell::SetWindowSubclass;

    let Ok(hwnd) = window.hwnd() else { return };
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(overlay_paint_proc), OVERLAY_SUBCLASS_ID, 0);
    }
}

/// Paint the current frozen BMP onto `dc`. Returns whether anything was drawn.
/// `try_lock` so a `WM_PAINT` that sneaks in while `present` is already
/// blitting cannot deadlock the UI thread.
#[cfg(windows)]
fn paint_overlay_dc(dc: windows::Win32::Graphics::Gdi::HDC) -> bool {
    let Some(app) = OVERLAY_APP.get() else {
        return false;
    };
    let Some(state) = app.try_state::<ScreenshotState>() else {
        return false;
    };
    let frame = match state.frame.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::WouldBlock) => return false,
        Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
    };
    match frame.as_ref() {
        Some(captured) => blit_dib_to_dc(dc, &captured.bmp).is_ok(),
        None => false,
    }
}

#[cfg(windows)]
unsafe extern "system" fn overlay_paint_proc(
    hwnd: windows::Win32::Foundation::HWND,
    message: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
    _subclass_id: usize,
    _ref_data: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::LRESULT;
    use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, HDC, PAINTSTRUCT};
    use windows::Win32::UI::Shell::DefSubclassProc;
    use windows::Win32::UI::WindowsAndMessaging::{WM_ERASEBKGND, WM_PAINT};

    if message == WM_ERASEBKGND {
        let dc = HDC(wparam.0 as *mut std::ffi::c_void);
        if paint_overlay_dc(dc) {
            return LRESULT(1);
        }
    }
    if message == WM_PAINT {
        // BeginPaint here so tao's DefWindowProc cannot erase the DIB with the
        // class brush. Skip DefSubclassProc: a second BeginPaint is illegal.
        let mut paint = PAINTSTRUCT::default();
        let dc = unsafe { BeginPaint(hwnd, &mut paint) };
        let _ = paint_overlay_dc(dc);
        unsafe {
            let _ = EndPaint(hwnd, &paint);
        }
        return LRESULT(0);
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

/// Capture the desktop, then blit the frame onto the hidden overlay and show it
/// right away; the webview only adds the mask and tools afterwards.
pub fn start(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    request_screen_capture_access();
    let state = app.state::<ScreenshotState>();
    if state.active.swap(true, Ordering::SeqCst) {
        eprintln!("screenshot: overlay is already open, ignoring request");
        return;
    }
    *lock(&state.started) = Some(std::time::Instant::now());
    let generation = state.generation.fetch_add(1, Ordering::SeqCst) + 1;

    let app = app.clone();
    // Capturing a 4K screen takes tens of milliseconds; keep the tray icon and
    // the shortcut thread responsive.
    std::thread::spawn(move || {
        let state = app.state::<ScreenshotState>();
        let started = std::time::Instant::now();
        let exclude = overlay_window_id(&app);
        let captured = match capture_desktop(exclude) {
            Ok(captured) => captured,
            Err(error) => {
                eprintln!("screenshot: capture failed: {error}");
                state.active.store(false, Ordering::SeqCst);
                return;
            }
        };
        eprintln!(
            "screenshot: capture finished in {:?} ({}x{} bmp, {} window rects)",
            started.elapsed(),
            captured.info.width,
            captured.info.height,
            captured.info.windows.len()
        );
        present(&app, &state, captured, generation);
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

/// Park the still-hidden overlay over the captured monitor, publish the frame,
/// paint the DIB onto the window surface and show it. The webview on top is
/// transparent, so revealing the overlay costs one GDI blit instead of letting
/// Chromium fetch, decode and paint 33MB before the user sees anything.
fn present(app: &AppHandle, state: &ScreenshotState, mut captured: Captured, generation: u64) {
    let Some(window) = ensure_window(app) else {
        state.active.store(false, Ordering::SeqCst);
        return;
    };

    // The protocol URL is cache-busted per capture so the webview can never
    // hand back the previous BMP.
    captured.info.url = frame_url(generation);
    let frame_width = captured.info.width;
    let frame_height = captured.info.height;
    let origin = captured.origin;
    let overlay_size = captured.overlay_size;
    *lock(&state.frame) = Some(captured);

    eprintln!(
        "screenshot: overlay staged {overlay_w}x{overlay_h} at {},{} (frame {frame_width}x{frame_height})",
        origin.0,
        origin.1,
        overlay_w = overlay_size.0,
        overlay_h = overlay_size.1,
    );

    // AppKit rejects window moves from a background thread; hide / size /
    // show all run on the event loop so the overlay actually covers the
    // captured monitor (especially on Retina macOS).
    let handle = app.clone();
    let window_for_main = window.clone();
    if let Err(error) = app.run_on_main_thread(move || {
        let state = handle.state::<ScreenshotState>();
        // A cancel (or a newer capture) may have landed while this closure was
        // queued; never reveal a stale frame.
        if state.generation.load(Ordering::SeqCst) != generation
            || !state.active.load(Ordering::SeqCst)
        {
            return;
        }
        let _ = window_for_main.hide();
        stage_overlay(&window_for_main, origin, overlay_size);
        style_screenshot_overlay(&window_for_main);
        // Re-assert the opaque window right before painting: the frozen DIB has
        // no per-pixel alpha, so a blur-behind surface would swallow it.
        #[cfg(windows)]
        make_window_opaque(&window_for_main);
        let blit = {
            let frame = lock(&state.frame);
            match frame.as_ref() {
                Some(captured) => native_blit(&window_for_main, &captured.bmp),
                None => Ok(std::time::Duration::ZERO),
            }
        };
        match blit {
            Ok(elapsed) => eprintln!("screenshot: native blit in {elapsed:?}"),
            Err(error) => eprintln!("screenshot: native blit failed: {error}"),
        }

        // Show even when the blit failed: the page can still paint its mask and
        // tools, and the user can cancel instead of being stuck on a hotkey.
        let _ = window_for_main.show();
        let _ = window_for_main.set_focus();
        style_screenshot_overlay(&window_for_main);
        // Force a paint through the subclass so DWM composites the DIB after
        // ShowWindow, not the class brush that would otherwise win the first
        // WM_PAINT.
        #[cfg(windows)]
        if let Ok(hwnd) = window_for_main.hwnd() {
            use windows::Win32::Graphics::Gdi::InvalidateRect;
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
        }
        let elapsed = lock(&state.started)
            .as_ref()
            .map(|started| started.elapsed());
        eprintln!(
            "screenshot: overlay visible{}",
            elapsed
                .map(|elapsed| format!(" after {elapsed:?}"))
                .unwrap_or_default()
        );

        // The frame is already in state; the event only asks the overlay for
        // its metadata (window rects, cursor) so it can paint the mask.
        let _ = window_for_main.emit(READY_EVENT, ());
    }) {
        eprintln!("screenshot: cannot reach the event loop, showing as is: {error}");
        stage_overlay(&window, origin, overlay_size);
        style_screenshot_overlay(&window);
        let _ = window.show();
        let _ = window.set_focus();
        let _ = window.emit(READY_EVENT, ());
    }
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
            .map(|captured| (captured.overlay_size, captured.origin))
    };
    let Some((overlay_size, origin)) = captured else {
        return;
    };
    stage_overlay(&window, origin, overlay_size);
}

/// Place the overlay over the captured monitor. macOS `Monitor::{x,y,width,height}`
/// are logical points (`CGDisplayBounds`); passing them as [`PhysicalSize`] on
/// a Retina display covers only a quarter of the screen. Windows GDI sizes are
/// already physical pixels.
fn stage_overlay(window: &tauri::WebviewWindow, origin: (i32, i32), size: (u32, u32)) {
    #[cfg(target_os = "macos")]
    {
        use tauri::{LogicalPosition, LogicalSize};
        let _ = window.set_size(LogicalSize::new(size.0 as f64, size.1 as f64));
        let _ = window.set_position(LogicalPosition::new(origin.0 as f64, origin.1 as f64));
    }
    #[cfg(not(target_os = "macos"))]
    {
        use tauri::{PhysicalPosition, PhysicalSize};
        let _ = window.set_size(PhysicalSize::new(size.0, size.1));
        let _ = window.set_position(PhysicalPosition::new(origin.0, origin.1));
    }
    let _ = window.set_always_on_top(true);
}

/// macOS: sit above the menu bar / Dock and skip the main window's rounded
/// chrome. Tauri `always_on_top` is only `NSFloatingWindowLevel` (3), which
/// stays under the menu bar and does not cover a full-screen space.
#[cfg(target_os = "macos")]
fn style_screenshot_overlay(window: &tauri::WebviewWindow) {
    use objc2_app_kit::{NSScreenSaverWindowLevel, NSWindow, NSWindowCollectionBehavior};

    let Ok(ptr) = window.ns_window() else { return };
    let ns_window: &NSWindow = unsafe { &*ptr.cast::<NSWindow>() };
    ns_window.setOpaque(true);
    ns_window.setHasShadow(false);
    ns_window.setSharingType(objc2_app_kit::NSWindowSharingType::None);
    ns_window.setLevel(NSScreenSaverWindowLevel);
    ns_window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::Transient
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    if let Some(view) = ns_window.contentView() {
        view.setWantsLayer(true);
        if let Some(layer) = view.layer() {
            layer.setCornerRadius(0.0);
            layer.setMasksToBounds(false);
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn style_screenshot_overlay(_window: &tauri::WebviewWindow) {}

/// CGWindowID of the overlay, so ScreenCaptureKit can leave it out of the
/// frozen frame. `None` if the overlay has not been created yet.
fn overlay_window_id(app: &AppHandle) -> Option<u32> {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::NSWindow;

        let window = app.get_webview_window(WINDOW_LABEL)?;
        let ptr = window.ns_window().ok()?;
        let ns_window: &NSWindow = unsafe { &*ptr.cast() };
        let number = ns_window.windowNumber();
        (number > 0).then_some(number as u32)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        None
    }
}

#[cfg(target_os = "macos")]
fn request_screen_capture_access() {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
        fn CGRequestScreenCaptureAccess() -> bool;
    }
    unsafe {
        if !CGPreflightScreenCaptureAccess() {
            let _ = CGRequestScreenCaptureAccess();
        }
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
    *lock(&state.started) = None;
}

fn capture_desktop(exclude_window_id: Option<u32>) -> Result<Captured, String> {
    let monitor = cursor_monitor()?;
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
        return Err("没有可用的显示器".into());
    }

    let scale = monitor.scale_factor().unwrap_or(1.0);
    let (cursor_x, cursor_y) = cursor_position()
        .map(|(cx, cy)| (cx - x, cy - y))
        .unwrap_or((0, 0));

    #[cfg(target_os = "macos")]
    {
        return capture_desktop_macos(
            &monitor,
            x,
            y,
            width,
            height,
            scale,
            cursor_x,
            cursor_y,
            exclude_window_id,
        );
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = exclude_window_id;
        // Window enumeration walks every HWND and queries DWM/COM; run it while
        // the pixels are being copied. The overlay is still hidden for both.
        let windows_thread = std::thread::spawn(move || {
            let started = std::time::Instant::now();
            let windows = monitor_windows(x, y, width, height);
            (windows, started.elapsed())
        });

        let gdi_started = std::time::Instant::now();
        let bmp = capture_bmp(&monitor, x, y, width, height);
        let gdi_elapsed = gdi_started.elapsed();
        let bmp_bytes = bmp.as_ref().map(Vec::len).unwrap_or(0);
        let (windows, windows_elapsed) = windows_thread
            .join()
            .unwrap_or_else(|_| (Vec::new(), std::time::Duration::ZERO));
        let bmp = bmp?;
        let (frame_w, frame_h) = bmp_pixel_size(&bmp).unwrap_or((width, height));
        let (cursor_x, cursor_y) =
            map_to_frame(cursor_x, cursor_y, width, height, frame_w, frame_h);
        let overlay_size = overlay_stage_size(width, height, frame_w, frame_h);

        eprintln!(
            "screenshot: gdi {width}x{height} in {gdi_elapsed:?} (bmp {bmp_bytes} bytes, frame {frame_w}x{frame_h}), windows {} in {windows_elapsed:?}",
            windows.len()
        );

        Ok(Captured {
            bmp,
            info: FrameInfo {
                width: frame_w,
                height: frame_h,
                monitors: vec![MonitorInfo {
                    x: 0,
                    y: 0,
                    width: frame_w,
                    height: frame_h,
                    scale,
                }],
                windows,
                cursor_x,
                cursor_y,
                url: String::new(),
            },
            origin: (x, y),
            overlay_size,
        })
    }
}

/// ScreenCaptureKit still of the monitor under the cursor, including the
/// desktop wallpaper and other apps. The overlay window is excluded so a
/// second capture cannot freeze our own dimmed frame.
#[cfg(target_os = "macos")]
fn capture_desktop_macos(
    monitor: &xcap::Monitor,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    scale: f32,
    cursor_x: i32,
    cursor_y: i32,
    exclude_window_id: Option<u32>,
) -> Result<Captured, String> {
    let display_id = monitor
        .id()
        .map_err(|error| format!("无法读取显示器：{error}"))?;
    let started = std::time::Instant::now();
    let (bmp, windows) = capture_sck(display_id, x, y, width, height, scale, exclude_window_id)?;
    let (frame_w, frame_h) = bmp_pixel_size(&bmp).unwrap_or((width, height));
    let windows = scale_window_rects(windows, width, height, frame_w, frame_h);
    let (cursor_x, cursor_y) = map_to_frame(cursor_x, cursor_y, width, height, frame_w, frame_h);
    let overlay_size = overlay_stage_size(width, height, frame_w, frame_h);
    eprintln!(
        "screenshot: screencapturekit {width}x{height} in {:?} (bmp {} bytes, frame {frame_w}x{frame_h}), windows {}",
        started.elapsed(),
        bmp.len(),
        windows.len()
    );
    Ok(Captured {
        bmp,
        info: FrameInfo {
            width: frame_w,
            height: frame_h,
            monitors: vec![MonitorInfo {
                x: 0,
                y: 0,
                width: frame_w,
                height: frame_h,
                scale,
            }],
            windows,
            cursor_x,
            cursor_y,
            url: String::new(),
        },
        origin: (x, y),
        overlay_size,
    })
}

#[cfg(target_os = "macos")]
fn capture_sck(
    display_id: u32,
    origin_x: i32,
    origin_y: i32,
    width: u32,
    height: u32,
    scale: f32,
    exclude_window_id: Option<u32>,
) -> Result<(Vec<u8>, Vec<WindowRect>), String> {
    use std::{sync::mpsc::sync_channel, time::Duration};

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::AnyClass;
    use objc2::AnyThread;
    use objc2_core_foundation::CFRetained;
    use objc2_core_graphics::CGImage;
    use objc2_foundation::{NSArray, NSError};
    use objc2_screen_capture_kit::{
        SCContentFilter, SCDisplay, SCScreenshotManager, SCShareableContent, SCStreamConfiguration,
        SCWindow,
    };

    if AnyClass::get(c"SCScreenshotManager").is_none() {
        return Err("当前系统不支持 ScreenCaptureKit 截图".into());
    }

    const TIMEOUT: Duration = Duration::from_secs(20);

    let content = {
        let (tx, rx) = sync_channel::<Result<Retained<SCShareableContent>, String>>(1);
        let handler = RcBlock::new(
            move |content: *mut SCShareableContent, error: *mut NSError| {
                let result =
                    if !error.is_null() {
                        Err(unsafe { &*error }.localizedDescription().to_string())
                    } else if content.is_null() {
                        Err("ScreenCaptureKit 没有返回可共享内容".into())
                    } else {
                        Ok(unsafe { Retained::retain(content) }
                            .expect("shareable content is not null"))
                    };
                let _ = tx.send(result);
            },
        );
        unsafe {
            SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
                false,
                true,
                &handler,
            );
        }
        match rx.recv_timeout(TIMEOUT) {
            Ok(Ok(content)) => content,
            Ok(Err(message)) => {
                return Err(format!(
                    "无法读取屏幕内容：{message}。请在系统设置 › 隐私与安全性 › 屏幕录制中允许 Xgrass。"
                ));
            }
            Err(_) => {
                return Err(
                    "等待屏幕录制授权超时。请在系统设置 › 隐私与安全性 › 屏幕录制中允许 Xgrass。"
                        .into(),
                );
            }
        }
    };

    let display: Retained<SCDisplay> = unsafe {
        content
            .displays()
            .iter()
            .find(|display| display.displayID() == display_id)
            .ok_or_else(|| "找不到当前显示器".to_string())?
    };

    let excluded: Vec<Retained<SCWindow>> = unsafe {
        content
            .windows()
            .iter()
            .filter(|window| exclude_window_id.is_some_and(|id| window.windowID() == id))
            .collect()
    };
    let excluded = NSArray::from_retained_slice(&excluded);

    let mut windows = Vec::new();
    unsafe {
        for (z, window) in content.windows().iter().enumerate() {
            if !window.isOnScreen() {
                continue;
            }
            if exclude_window_id.is_some_and(|id| window.windowID() == id) {
                continue;
            }
            let frame = window.frame();
            let left = frame.origin.x.round() as i32;
            let top = frame.origin.y.round() as i32;
            let right = (frame.origin.x + frame.size.width).round() as i32;
            let bottom = (frame.origin.y + frame.size.height).round() as i32;
            if let Some(rect) = clip_to_monitor(
                left,
                top,
                right,
                bottom,
                origin_x,
                origin_y,
                width as i32,
                height as i32,
                z as u32,
            ) {
                windows.push(rect);
            }
        }
    }

    let pixel_width = ((width as f32) * scale.max(1.0)).round() as usize;
    let pixel_height = ((height as f32) * scale.max(1.0)).round() as usize;
    if pixel_width == 0 || pixel_height == 0 {
        return Err("显示器尺寸无效".into());
    }

    let image = {
        let (tx, rx) = sync_channel::<Result<CFRetained<CGImage>, String>>(1);
        let handler = RcBlock::new(move |image: *mut CGImage, error: *mut NSError| {
            let result = if !error.is_null() {
                Err(unsafe { &*error }.localizedDescription().to_string())
            } else {
                match std::ptr::NonNull::new(image) {
                    Some(ptr) => Ok(unsafe { CFRetained::retain(ptr) }),
                    None => Err("ScreenCaptureKit 没有返回图像".into()),
                }
            };
            let _ = tx.send(result);
        });
        unsafe {
            let filter = SCContentFilter::initWithDisplay_excludingWindows(
                SCContentFilter::alloc(),
                &display,
                &excluded,
            );
            let configuration = SCStreamConfiguration::new();
            configuration.setWidth(pixel_width);
            configuration.setHeight(pixel_height);
            configuration.setShowsCursor(false);
            SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
                &filter,
                &configuration,
                Some(&handler),
            );
        }
        match rx.recv_timeout(TIMEOUT) {
            Ok(Ok(image)) => image,
            Ok(Err(message)) => {
                return Err(format!(
                    "截取屏幕失败：{message}。请在系统设置 › 隐私与安全性 › 屏幕录制中允许 Xgrass。"
                ));
            }
            Err(_) => return Err("截取屏幕超时".into()),
        }
    };

    let bmp = cgimage_to_bmp(&image)?;
    Ok((bmp, windows))
}

#[cfg(target_os = "macos")]
fn cgimage_to_bmp(image: &objc2_core_graphics::CGImage) -> Result<Vec<u8>, String> {
    use objc2_core_graphics::{CGDataProvider, CGImage, CGImageAlphaInfo};

    let width = CGImage::width(Some(image));
    let height = CGImage::height(Some(image));
    let bits_per_pixel = CGImage::bits_per_pixel(Some(image));
    let bytes_per_row = CGImage::bytes_per_row(Some(image));
    if width == 0 || height == 0 {
        return Err("截到了空画面".into());
    }
    if bits_per_pixel != 32 {
        return Err(format!("不支持的截图像素格式（{bits_per_pixel} bpp）"));
    }
    let row_bytes = width * 4;
    if bytes_per_row < row_bytes {
        return Err("截图像素行宽不足".into());
    }
    let provider =
        CGImage::data_provider(Some(image)).ok_or_else(|| "无法读取截图像素".to_string())?;
    let data =
        CGDataProvider::data(Some(&provider)).ok_or_else(|| "无法复制截图像素".to_string())?;
    let raw = data.to_vec();
    let swap_rb = matches!(
        CGImage::alpha_info(Some(image)),
        CGImageAlphaInfo::PremultipliedLast
            | CGImageAlphaInfo::Last
            | CGImageAlphaInfo::NoneSkipLast
    );
    let mut bmp = bmp_skeleton(width as u32, height as u32);
    bmp.reserve_exact(row_bytes * height);
    for row in raw.chunks_exact(bytes_per_row).take(height) {
        let pixels = &row[..row_bytes];
        if swap_rb {
            for px in pixels.chunks_exact(4) {
                bmp.extend_from_slice(&[px[2], px[1], px[0], 0xFF]);
            }
        } else {
            for px in pixels.chunks_exact(4) {
                bmp.extend_from_slice(&[px[0], px[1], px[2], 0xFF]);
            }
        }
    }
    Ok(bmp)
}

/// macOS overlay window uses logical points; the BMP stays at native pixels.
/// Everywhere else the capture size is already what `set_size(PhysicalSize)` wants.
fn overlay_stage_size(logical_w: u32, logical_h: u32, frame_w: u32, frame_h: u32) -> (u32, u32) {
    if cfg!(target_os = "macos") {
        (logical_w, logical_h)
    } else {
        (frame_w, frame_h)
    }
}

fn bmp_pixel_size(bmp: &[u8]) -> Option<(u32, u32)> {
    if bmp.len() < 26 {
        return None;
    }
    let width = i32::from_le_bytes(bmp[18..22].try_into().ok()?);
    let height = i32::from_le_bytes(bmp[22..26].try_into().ok()?);
    if width <= 0 {
        return None;
    }
    Some((width as u32, height.unsigned_abs()))
}

fn map_to_frame(x: i32, y: i32, from_w: u32, from_h: u32, to_w: u32, to_h: u32) -> (i32, i32) {
    if from_w == 0 || from_h == 0 {
        return (x, y);
    }
    (
        (x as i64 * to_w as i64 / from_w as i64) as i32,
        (y as i64 * to_h as i64 / from_h as i64) as i32,
    )
}

/// Window hover rects are collected in monitor points; the overlay paints in
/// native frame pixels. On a 1× display this is a no-op.
fn scale_window_rects(
    rects: Vec<WindowRect>,
    from_w: u32,
    from_h: u32,
    to_w: u32,
    to_h: u32,
) -> Vec<WindowRect> {
    if from_w == 0 || from_h == 0 || (from_w == to_w && from_h == to_h) {
        return rects;
    }
    rects
        .into_iter()
        .filter_map(|rect| {
            let (x, y) = map_to_frame(rect.x, rect.y, from_w, from_h, to_w, to_h);
            let width = (rect.width as u64 * to_w as u64 / from_w as u64) as u32;
            let height = (rect.height as u64 * to_h as u64 / from_h as u64) as u32;
            (width >= 8 && height >= 8).then_some(WindowRect {
                x,
                y,
                width,
                height,
                z: rect.z,
            })
        })
        .collect()
}

/// URL of the frozen BMP for the overlay. Windows WebView2 maps the custom
/// scheme to `http://screenshot.localhost`; other platforms keep the scheme.
#[cfg(windows)]
fn frame_url(generation: u64) -> String {
    format!("http://screenshot.localhost/frame?g={generation}")
}

#[cfg(not(windows))]
fn frame_url(generation: u64) -> String {
    format!("screenshot://localhost/frame?g={generation}")
}

/// Answer the overlay's `fetch` with the current frame as a BMP. The body is
/// handed to WebView2 as a protocol response, so no 33MB IPC round trip.
pub fn protocol_response(
    app: &AppHandle,
    request: &tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    use tauri::http::{Response, StatusCode};

    let started = std::time::Instant::now();
    let bmp = if request.uri().path().ends_with("/frame") {
        let state = app.state::<ScreenshotState>();
        let frame = lock(&state.frame);
        frame.as_ref().map(|captured| {
            // GDI leaves the fourth byte at zero. BMP BI_RGB has no alpha
            // channel, but normalizing it keeps decoders that inspect it from
            // treating the frame as transparent. This is the lazy decode path
            // (mosaic / confirm), never the hot reveal.
            let mut bmp = captured.bmp.clone();
            for pixel in bmp[54..].as_chunks_mut::<4>().0 {
                pixel[3] = 0xFF;
            }
            bmp
        })
    } else {
        None
    };

    let (status, content_type, body) = match bmp {
        Some(bmp) => {
            eprintln!(
                "screenshot: protocol served {} bytes in {:?}",
                bmp.len(),
                started.elapsed()
            );
            (StatusCode::OK, "image/bmp", bmp)
        }
        None => (StatusCode::NOT_FOUND, "text/plain", b"no frame".to_vec()),
    };

    Response::builder()
        .status(status)
        .header("Content-Type", content_type)
        .header("Cache-Control", "no-store")
        .header("Access-Control-Allow-Origin", "*")
        .body(body)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

/// BMP header for a 32-bit top-down BGRA image.
fn bmp_header(width: u32, height: u32) -> [u8; 54] {
    let pixel_bytes = width.saturating_mul(height).saturating_mul(4);
    let file_size = 54u32.saturating_add(pixel_bytes);
    let mut header = [0u8; 54];
    header[0] = b'B';
    header[1] = b'M';
    header[2..6].copy_from_slice(&file_size.to_le_bytes());
    header[10..14].copy_from_slice(&54u32.to_le_bytes());
    header[14..18].copy_from_slice(&40u32.to_le_bytes());
    header[18..22].copy_from_slice(&(width as i32).to_le_bytes());
    // Negative height means top-down, which matches both GDI output and the
    // overlay's screen coordinates.
    header[22..26].copy_from_slice(&(-(height as i32)).to_le_bytes());
    header[26..28].copy_from_slice(&1u16.to_le_bytes());
    header[28..30].copy_from_slice(&32u16.to_le_bytes());
    // biCompression = BI_RGB (0) and the rest of the header stay zero, except
    // the pixel payload size.
    header[34..38].copy_from_slice(&pixel_bytes.to_le_bytes());
    header
}

fn bmp_skeleton(width: u32, height: u32) -> Vec<u8> {
    let mut bmp = Vec::with_capacity(54 + width as usize * height as usize * 4);
    bmp.extend_from_slice(&bmp_header(width, height));
    bmp
}

/// Capture the monitor with GDI: BitBlt into a top-down 32-bit DIB and copy
/// the BGRA pixels straight behind a BMP header. This is the same path
/// `QScreen::grabWindow` takes, and it never converts channels or encodes.
#[cfg(windows)]
fn capture_bmp(
    _monitor: &xcap::Monitor,
    origin_x: i32,
    origin_y: i32,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    use std::{ffi::c_void, mem::size_of, slice};

    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HGDIOBJ,
        SRCCOPY,
    };

    if width > i32::MAX as u32 || height > i32::MAX as u32 {
        return Err("显示器尺寸超出 GDI 上限".into());
    }
    let width_i = width as i32;
    let height_i = height as i32;
    let pixel_bytes = width as usize * height as usize * 4;
    if pixel_bytes == 0 {
        return Err("没有可用的显示器".into());
    }

    let bitmap_info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width_i,
            biHeight: -height_i,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: pixel_bytes as u32,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bmp = bmp_skeleton(width, height);
    let mut bits: *mut c_void = std::ptr::null_mut();
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return Err("无法获取屏幕画布".into());
        }
        let memory = CreateCompatibleDC(Some(screen));
        if memory.is_invalid() {
            ReleaseDC(None, screen);
            return Err("无法创建临时画布".into());
        }

        let dib = match CreateDIBSection(
            Some(memory),
            &bitmap_info,
            DIB_RGB_COLORS,
            &mut bits,
            None,
            0,
        ) {
            Ok(dib) => dib,
            Err(error) => {
                let _ = DeleteDC(memory);
                ReleaseDC(None, screen);
                return Err(format!("无法创建截图位图：{error}"));
            }
        };

        let previous = SelectObject(memory, HGDIOBJ(dib.0));
        // CAPTUREBLT keeps layered windows (tooltips, some overlays) in the shot.
        let blitted = BitBlt(
            memory,
            0,
            0,
            width_i,
            height_i,
            Some(screen),
            origin_x,
            origin_y,
            SRCCOPY | CAPTUREBLT,
        );
        if blitted.is_ok() && !bits.is_null() {
            bmp.extend_from_slice(slice::from_raw_parts(bits as *const u8, pixel_bytes));
        }
        let _ = SelectObject(memory, previous);
        let _ = DeleteObject(HGDIOBJ(dib.0));
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);

        blitted.map_err(|error| format!("无法截取屏幕：{error}"))?;
        if bits.is_null() {
            return Err("截图画布不可用".into());
        }
    }

    // GDI leaves the fourth byte at zero. BMP BI_RGB has no alpha channel, so
    // the decoders never see it as premultiplied; it is normalized only when
    // the BMP is actually served (`protocol_response`), keeping this hot path
    // off 8M pixels.
    Ok(bmp)
}

/// Paint the frozen BMP onto a device context. `SetDIBitsToDevice` reads the
/// BMP's pixel payload in place, so this adds no copy on top of the capture.
#[cfg(windows)]
fn blit_dib_to_dc(dc: windows::Win32::Graphics::Gdi::HDC, bmp: &[u8]) -> Result<(), String> {
    use std::{ffi::c_void, mem::size_of};

    use windows::Win32::Graphics::Gdi::{
        SetDIBitsToDevice, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };

    const HEADER: usize = 54;
    let header = bmp.get(..HEADER).ok_or("截图数据不完整")?;
    let width = i32::from_le_bytes(header[18..22].try_into().map_err(|_| "截图头损坏")?);
    // Negative height means top-down, which is what `capture_bmp` writes.
    let signed_height = i32::from_le_bytes(header[22..26].try_into().map_err(|_| "截图头损坏")?);
    let height = signed_height.unsigned_abs();
    if width <= 0 || height == 0 {
        return Err("截图尺寸无效".into());
    }
    let expected = width as usize * height as usize * 4;
    let pixels = bmp.get(HEADER..HEADER + expected).ok_or("截图数据不完整")?;

    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: signed_height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: expected as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    let lines = unsafe {
        SetDIBitsToDevice(
            dc,
            0,
            0,
            width as u32,
            height,
            0,
            0,
            0,
            height,
            pixels.as_ptr() as *const c_void,
            &info,
            DIB_RGB_COLORS,
        )
    };
    if lines == 0 {
        return Err("GDI 拒绝绘制截图".into());
    }
    Ok(())
}

/// Blit the frame onto the overlay window. The page paints transparently above
/// it, so everything drawn here shows through the webview.
#[cfg(windows)]
fn native_blit(window: &tauri::WebviewWindow, bmp: &[u8]) -> Result<std::time::Duration, String> {
    use windows::Win32::Graphics::Gdi::{GetDC, ReleaseDC};

    let hwnd = window.hwnd().map_err(|error| error.to_string())?;
    let started = std::time::Instant::now();
    let dc = unsafe { GetDC(Some(hwnd)) };
    if dc.is_invalid() {
        return Err("无法获取截图窗口画布".into());
    }
    let result = blit_dib_to_dc(dc, bmp);
    unsafe { ReleaseDC(Some(hwnd), dc) };
    result?;
    Ok(started.elapsed())
}

/// Off Windows the frozen desktop never reaches the window surface; the page
/// decodes the protocol BMP right after the reveal instead.
#[cfg(not(windows))]
fn native_blit(_window: &tauri::WebviewWindow, _bmp: &[u8]) -> Result<std::time::Duration, String> {
    Ok(std::time::Duration::ZERO)
}

/// Linux fallback: capture through xcap and convert RGBA to BMP BGRA.
/// macOS uses ScreenCaptureKit in [`capture_desktop_macos`] instead.
#[cfg(not(any(windows, target_os = "macos")))]
fn capture_bmp(
    monitor: &xcap::Monitor,
    _origin_x: i32,
    _origin_y: i32,
    _width: u32,
    _height: u32,
) -> Result<Vec<u8>, String> {
    let image = monitor
        .capture_image()
        .map_err(|error| format!("无法截取显示器：{error}"))?;
    let width = image.width();
    let height = image.height();
    let rgba = image.into_raw();
    let mut bmp = bmp_skeleton(width, height);
    bmp.reserve_exact(rgba.len());
    for pixel in rgba.chunks_exact(4) {
        bmp.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 0xFF]);
    }
    Ok(bmp)
}

/// The monitor the cursor is on; falls back to the first one when the cursor
/// cannot be resolved (non-Windows, or a gap between screens).
fn cursor_monitor() -> Result<xcap::Monitor, String> {
    if let Some((x, y)) = cursor_position() {
        if let Ok(monitor) = xcap::Monitor::from_point(x, y) {
            return Ok(monitor);
        }
    }
    xcap::Monitor::all()
        .map_err(|error| format!("无法读取显示器：{error}"))?
        .into_iter()
        .next()
        .ok_or_else(|| "没有可用的显示器".to_string())
}

#[cfg(windows)]
fn cursor_position() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point).ok()? };
    Some((point.x, point.y))
}

#[cfg(target_os = "macos")]
fn cursor_position() -> Option<(i32, i32)> {
    use objc2_app_kit::NSEvent;

    let loc = NSEvent::mouseLocation();
    let monitors = xcap::Monitor::all().ok()?;
    let primary = monitors
        .iter()
        .find(|monitor| monitor.is_primary().unwrap_or(false))?;
    let height = primary.height().ok()? as f64;
    Some((loc.x.round() as i32, (height - loc.y).round() as i32))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn cursor_position() -> Option<(i32, i32)> {
    None
}

/// Clip a screen-space window rectangle onto a monitor and convert it into
/// overlay coordinates (physical pixels relative to the monitor origin).
fn clip_to_monitor(
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    origin_x: i32,
    origin_y: i32,
    width: i32,
    height: i32,
    z: u32,
) -> Option<WindowRect> {
    /// Windows and controls smaller than this are impossible to aim at.
    const MIN_EDGE: i32 = 8;
    let left = left.max(origin_x);
    let top = top.max(origin_y);
    let right = right.min(origin_x + width);
    let bottom = bottom.min(origin_y + height);
    let rect_width = right - left;
    let rect_height = bottom - top;
    if rect_width < MIN_EDGE || rect_height < MIN_EDGE {
        return None;
    }
    Some(WindowRect {
        x: left - origin_x,
        y: top - origin_y,
        width: rect_width as u32,
        height: rect_height as u32,
        z,
    })
}

/// Rectangles of the windows actually drawn on the captured monitor, in
/// physical pixels relative to its top-left. `EnumWindows` walks front to back,
/// so `z` (0 = frontmost) lets the overlay mimic `WindowFromPoint` instead of
/// picking the smallest rectangle, which could be a covered window.
#[cfg(windows)]
fn monitor_windows(origin_x: i32, origin_y: i32, width: u32, height: u32) -> Vec<WindowRect> {
    use std::{ffi::c_void, mem::size_of};

    use windows::core::{BOOL, GUID};
    use windows::Win32::Foundation::{HWND, LPARAM, RECT, TRUE};
    use windows::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::IVirtualDesktopManager;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, EnumWindows, GetClassNameW, GetLayeredWindowAttributes, GetWindowLongW,
        GetWindowRect, IsIconic, IsWindowVisible, GWL_EXSTYLE, LAYERED_WINDOW_ATTRIBUTES_FLAGS,
        LWA_ALPHA, WS_EX_LAYERED, WS_EX_TRANSPARENT,
    };

    /// Enough to cover a busy desktop without flooding the IPC payload.
    const MAX_RECTS: usize = 512;
    /// `VirtualDesktopManager` is not exported as a symbol by the windows crate.
    const CLSID_VIRTUAL_DESKTOP_MANAGER: GUID =
        GUID::from_u128(0xAA509086_5CA9_4C25_8F95_589D3C07B48A);

    fn window_bounds(hwnd: HWND, top_level: bool) -> Option<RECT> {
        let mut rect = RECT::default();
        if top_level {
            // The visible frame, without Win10+'s invisible resize border that
            // `GetWindowRect` includes. Falls back when DWM has no frame yet.
            let extended = unsafe {
                DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_EXTENDED_FRAME_BOUNDS,
                    &mut rect as *mut RECT as *mut c_void,
                    size_of::<RECT>() as u32,
                )
            }
            .is_ok();
            if extended && rect.right > rect.left && rect.bottom > rect.top {
                return Some(rect);
            }
        }
        unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
        Some(rect)
    }

    fn is_cloaked(hwnd: HWND) -> bool {
        let mut cloaked = 0u32;
        let ok = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                &mut cloaked as *mut u32 as *mut c_void,
                size_of::<u32>() as u32,
            )
        }
        .is_ok();
        ok && cloaked != 0
    }

    fn ex_style(hwnd: HWND) -> u32 {
        unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 }
    }

    fn is_click_through(hwnd: HWND) -> bool {
        ex_style(hwnd) & WS_EX_TRANSPARENT.0 != 0
    }

    fn is_fully_transparent(hwnd: HWND) -> bool {
        if ex_style(hwnd) & WS_EX_LAYERED.0 == 0 {
            return false;
        }
        let mut alpha = 0u8;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
        let ok =
            unsafe { GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)) }
                .is_ok();
        ok && flags.0 & LWA_ALPHA.0 != 0 && alpha == 0
    }

    fn ignored_window_class(hwnd: HWND) -> bool {
        let mut buffer = [0u16; 128];
        let length = unsafe { GetClassNameW(hwnd, &mut buffer) };
        if length <= 0 {
            return false;
        }
        let name = String::from_utf16_lossy(&buffer[..length as usize]).to_ascii_lowercase();
        name.starts_with("tooltips_class32")
            || name.starts_with("ime")
            || name.starts_with("msctfime")
            || name.starts_with("sysshadow")
    }

    fn on_current_desktop(desktop: Option<&IVirtualDesktopManager>, hwnd: HWND) -> bool {
        let Some(desktop) = desktop else {
            return true;
        };
        match unsafe { desktop.IsWindowOnCurrentVirtualDesktop(hwnd) } {
            Ok(on_current) => on_current.as_bool(),
            // System windows (taskbar helpers, shell hosts) may reject the
            // query; keep them rather than dropping half the desktop.
            Err(_) => true,
        }
    }

    struct Collector {
        origin_x: i32,
        origin_y: i32,
        width: i32,
        height: i32,
        /// Z order of the top-level window being processed; children inherit it.
        z: u32,
        /// Raw screen bounds of that top-level, for the strict-smaller check.
        parent: Option<RECT>,
        desktop: Option<IVirtualDesktopManager>,
        rects: Vec<WindowRect>,
    }

    impl Collector {
        fn full(&self) -> bool {
            self.rects.len() >= MAX_RECTS
        }

        /// Push a window/control that passed the visibility filters. Returns its
        /// raw screen bounds when it was kept, so children can compare against it.
        fn push(&mut self, hwnd: HWND) -> Option<RECT> {
            let rect = window_bounds(hwnd, self.parent.is_none())?;
            if let Some(parent) = self.parent {
                let child_width = rect.right - rect.left;
                let child_height = rect.bottom - rect.top;
                let parent_width = parent.right - parent.left;
                let parent_height = parent.bottom - parent.top;
                // Drop ghosts that cover the whole parent (often the same HWND
                // re-registered as a child) and anything larger than it.
                if child_width > parent_width
                    || child_height > parent_height
                    || (child_width == parent_width && child_height == parent_height)
                {
                    return None;
                }
            }
            let next = clip_to_monitor(
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                self.origin_x,
                self.origin_y,
                self.width,
                self.height,
                self.z,
            )?;
            if !self.rects.contains(&next) {
                self.rects.push(next);
            }
            Some(rect)
        }
    }

    unsafe extern "system" fn collect_child(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let collector = &mut *(lparam.0 as *mut Collector);
        if collector.full() {
            return BOOL(0);
        }
        if !IsWindowVisible(hwnd).as_bool()
            || ignored_window_class(hwnd)
            || is_cloaked(hwnd)
            || is_click_through(hwnd)
            || is_fully_transparent(hwnd)
        {
            return TRUE;
        }
        collector.push(hwnd);
        TRUE
    }

    unsafe extern "system" fn collect_top(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let collector = &mut *(lparam.0 as *mut Collector);
        if collector.full() {
            return BOOL(0);
        }
        if !IsWindowVisible(hwnd).as_bool()
            || IsIconic(hwnd).as_bool()
            || ignored_window_class(hwnd)
            || is_cloaked(hwnd)
            || is_click_through(hwnd)
            || is_fully_transparent(hwnd)
            || !on_current_desktop(collector.desktop.as_ref(), hwnd)
        {
            return TRUE;
        }
        collector.parent = None;
        let Some(rect) = collector.push(hwnd) else {
            return TRUE;
        };
        // Children are not returned in Z order by `EnumChildWindows`; they all
        // share the parent's Z, so the overlay picks the smallest area among
        // that window's controls.
        collector.parent = Some(rect);
        let _ = EnumChildWindows(Some(hwnd), Some(collect_child), lparam);
        collector.parent = None;
        collector.z += 1;
        TRUE
    }

    let com_initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
    let desktop = unsafe {
        CoCreateInstance::<_, IVirtualDesktopManager>(
            &CLSID_VIRTUAL_DESKTOP_MANAGER,
            None,
            CLSCTX_ALL,
        )
        .ok()
    };
    let mut collector = Collector {
        origin_x,
        origin_y,
        width: width as i32,
        height: height as i32,
        z: 0,
        parent: None,
        desktop,
        rects: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(
            Some(collect_top),
            LPARAM(&mut collector as *mut Collector as isize),
        );
    }
    drop(collector.desktop.take());
    if com_initialized {
        unsafe { CoUninitialize() };
    }
    collector.rects
}

#[cfg(not(any(windows, target_os = "macos")))]
fn monitor_windows(_origin_x: i32, _origin_y: i32, _width: u32, _height: u32) -> Vec<WindowRect> {
    Vec::new()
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

/// Persist the accelerator as a local desktop preference only. Switching to a
/// remote node never changes that node's settings/hotkey.
fn persist_shortcut(app: &AppHandle, shortcut: &str) -> Result<(), String> {
    crate::desktop_prefs::set_screenshot_shortcut(app, shortcut)
}

#[tauri::command]
pub fn screenshot_frame(state: State<'_, ScreenshotState>) -> Result<FrameInfo, String> {
    lock(&state.frame)
        .as_ref()
        .map(|captured| captured.info.clone())
        .ok_or_else(|| "没有可用的截图".to_string())
}

/// A crop rectangle inside the frozen frame, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CropRect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

/// Copy the annotated crop to the clipboard, attach it to the composer and
/// bring the main window back.
///
/// The crop is taken before [`cancel`], which drops the frozen frame; the PNG
/// encode runs after the overlay is gone, on its own thread, so closing the
/// overlay never waits for a 4K encode.
#[tauri::command]
pub fn finish_screenshot(app: AppHandle, request: Request<'_>) -> Result<(), String> {
    let started = std::time::Instant::now();
    let (width, height, rgba) = crop_request(&app, &request)?;
    let cropped = started.elapsed();

    let clipboard_started = std::time::Instant::now();
    copy_to_clipboard(width, height, rgba.clone())?;
    eprintln!("screenshot: clipboard in {:?}", clipboard_started.elapsed());

    cancel(&app);
    crate::show_main_window(&app);
    eprintln!(
        "screenshot: overlay closed {:?} after finish (crop took {cropped:?})",
        started.elapsed()
    );

    // Timestamped names keep two captures from looking like the same
    // attachment to the composer's name+size de-duplication; the id keeps the
    // bytes of two captures in the same second apart.
    let stamp = file_stamp();
    let name = format!("screenshot-{stamp}.png");
    let serial = app
        .state::<ScreenshotState>()
        .crops
        .fetch_add(1, Ordering::SeqCst)
        + 1;
    let id = format!("{stamp}-{serial}");

    std::thread::spawn(move || {
        let encode_started = std::time::Instant::now();
        let png = match encode_png(&rgba, width, height) {
            Ok(png) => png,
            Err(error) => {
                eprintln!("screenshot: cannot encode the crop: {error}");
                return;
            }
        };
        eprintln!(
            "screenshot: png encode in {:?} ({} bytes, {width}x{height})",
            encode_started.elapsed(),
            png.len()
        );
        let state = app.state::<ScreenshotState>();
        *lock(&state.crop) = Some(StoredCrop {
            id: id.clone(),
            png: Arc::new(png),
        });
        let _ = app.emit_to(
            "main",
            CAPTURED_EVENT,
            serde_json::json!({ "name": name, "id": id }),
        );
    });
    Ok(())
}

/// Hand the encoded crop to the main window, exactly once. The PNG never
/// travels as base64: `Response` sends it as binary IPC, which works the same
/// on every platform without CORS or a second decode.
#[tauri::command]
pub fn take_screenshot_crop(
    state: State<'_, ScreenshotState>,
    id: String,
) -> Result<tauri::ipc::Response, String> {
    let mut slot = lock(&state.crop);
    let matches = slot.as_ref().map(|stored| stored.id == id).unwrap_or(false);
    if !matches {
        return Err("截图已过期".into());
    }
    let stored = slot.take().ok_or_else(|| "没有可用的截图".to_string())?;
    let png = match Arc::try_unwrap(stored.png) {
        Ok(png) => png,
        Err(shared) => shared.as_ref().clone(),
    };
    Ok(tauri::ipc::Response::new(png))
}

#[tauri::command]
pub fn save_screenshot(app: AppHandle, request: Request<'_>) -> Result<(), String> {
    let (width, height, rgba) = crop_request(&app, &request)?;
    let started = std::time::Instant::now();
    let png = encode_png(&rgba, width, height)?;
    eprintln!(
        "screenshot: png encode in {:?} ({} bytes, {width}x{height}) for save",
        started.elapsed(),
        png.len()
    );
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

/// Crop the frozen frame to the request's rectangle and composite the page's
/// annotation layer on top. Returns the RGBA pixels and the crop size.
fn crop_request(app: &AppHandle, request: &Request<'_>) -> Result<(u32, u32, Vec<u8>), String> {
    let body = raw_body(request)?;
    let (requested, overlay) = parse_crop_request(body)?;
    let state = app.state::<ScreenshotState>();
    let started = std::time::Instant::now();
    let (rect, mut rgba) = {
        // Hold the frame only for the copy; a new capture may claim the lock
        // while the composite and clipboard write run.
        let frame = lock(&state.frame);
        let captured = frame.as_ref().ok_or_else(|| "没有可用的截图".to_string())?;
        let rect = clamp_crop(requested, captured.info.width, captured.info.height)?;
        let rgba = crop_bgra(
            &captured.bmp,
            captured.info.width,
            captured.info.height,
            rect,
        )?;
        (rect, rgba)
    };
    let cropped = started.elapsed();

    let composite_started = std::time::Instant::now();
    if let Some(overlay) = overlay {
        composite_overlay(&mut rgba, overlay)?;
    }
    eprintln!(
        "screenshot: crop {}x{} in {cropped:?}, overlay composite in {:?}",
        rect.width,
        rect.height,
        composite_started.elapsed()
    );
    Ok((rect.width, rect.height, rgba))
}

/// Decode the request body the overlay sends for confirm / save: four
/// little-endian `u32` followed by an optional `width * height * 4` RGBA
/// annotation layer. A malformed or stale payload has to fail here instead of
/// indexing past the BMP.
fn parse_crop_request(body: &[u8]) -> Result<(CropRect, Option<&[u8]>), String> {
    let header = body.get(..CROP_HEADER).ok_or("截图请求头不完整")?;
    let field = |index: usize| {
        let start = index * 4;
        u32::from_le_bytes(
            header[start..start + 4]
                .try_into()
                .expect("a four-byte window of the checked header"),
        )
    };
    let rect = CropRect {
        x: field(0),
        y: field(1),
        width: field(2),
        height: field(3),
    };
    if rect.width == 0 || rect.height == 0 {
        return Err("截图区域为空".into());
    }

    let overlay = &body[CROP_HEADER..];
    if overlay.is_empty() {
        return Ok((rect, None));
    }
    let expected = rect.width as usize * rect.height as usize * 4;
    if overlay.len() != expected {
        return Err(format!(
            "标注数据长度不符（{} != {expected}）",
            overlay.len()
        ));
    }
    Ok((rect, Some(overlay)))
}

/// Clamp a requested crop onto the frame. The overlay rounds selection edges
/// against a viewport that can be a pixel larger than the captured monitor, and
/// a stale request belongs to a monitor that may no longer be the captured one.
fn clamp_crop(rect: CropRect, frame_width: u32, frame_height: u32) -> Result<CropRect, String> {
    if frame_width == 0 || frame_height == 0 {
        return Err("截图尺寸无效".into());
    }
    let left = rect.x.min(frame_width - 1);
    let top = rect.y.min(frame_height - 1);
    let right = (rect.x as u64 + rect.width as u64).min(frame_width as u64) as u32;
    let bottom = (rect.y as u64 + rect.height as u64).min(frame_height as u64) as u32;
    if right <= left || bottom <= top {
        return Err("截图区域为空".into());
    }
    Ok(CropRect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
}

/// Crop a top-down 32-bit BGRA BMP into tightly packed RGBA. Every row is one
/// `memcpy` inside the BGRA buffer, then the channels are swapped and alpha is
/// forced opaque: GDI leaves the fourth byte at zero and some X11 captures are
/// not 255 either, while BMP BI_RGB carries no alpha at all.
fn crop_bgra(
    bmp: &[u8],
    frame_width: u32,
    frame_height: u32,
    rect: CropRect,
) -> Result<Vec<u8>, String> {
    /// Bytes in [`bmp_header`].
    const HEADER: usize = 54;

    let rect = clamp_crop(rect, frame_width, frame_height)?;
    let stride = frame_width as usize * 4;
    let pixels_len = stride
        .checked_mul(frame_height as usize)
        .ok_or("截图尺寸过大")?;
    let end = HEADER.checked_add(pixels_len).ok_or("截图尺寸过大")?;
    let pixels = bmp.get(HEADER..end).ok_or("截图数据不完整")?;

    let row_bytes = rect.width as usize * 4;
    let mut rgba = vec![0u8; row_bytes * rect.height as usize];
    for row in 0..rect.height as usize {
        let start = (rect.y as usize + row) * stride + rect.x as usize * 4;
        rgba[row * row_bytes..(row + 1) * row_bytes]
            .copy_from_slice(&pixels[start..start + row_bytes]);
    }
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        pixel[3] = 0xFF;
    }
    Ok(rgba)
}

/// Alpha-over a non-premultiplied RGBA layer onto the opaque crop, in place.
fn composite_overlay(crop: &mut [u8], overlay: &[u8]) -> Result<(), String> {
    if overlay.is_empty() {
        return Ok(());
    }
    if crop.len() != overlay.len() {
        return Err(format!(
            "标注层与截图区域尺寸不一致（{} != {}）",
            overlay.len(),
            crop.len()
        ));
    }
    for (destination, source) in crop.chunks_exact_mut(4).zip(overlay.chunks_exact(4)) {
        let alpha = source[3] as u32;
        if alpha == 0 {
            continue;
        }
        if alpha == 255 {
            destination.copy_from_slice(source);
            continue;
        }
        let inverse = 255 - alpha;
        for channel in 0..3 {
            let blended = source[channel] as u32 * alpha + destination[channel] as u32 * inverse;
            destination[channel] = ((blended + 127) / 255) as u8;
        }
        destination[3] = 0xFF;
    }
    Ok(())
}

/// Encode RGBA as PNG. `Fast` keeps a 4K capture inside the ~100ms budget that
/// matters for a screenshot; the file is larger than a maximally compressed one
/// but still far smaller than the raw pixels.
fn encode_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Adaptive)
        .write_image(rgba, width, height, ExtendedColorType::Rgba8)
        .map_err(|error| format!("无法编码截图：{error}"))?;
    Ok(png)
}

/// Put the crop on the clipboard. Off Linux the write is synchronous; on Linux
/// the content is owned by this process and disappears when the `Clipboard` is
/// dropped, so a detached thread keeps serving it until another application
/// takes over. Waiting there must never block closing the overlay.
fn copy_to_clipboard(width: u32, height: u32, rgba: Vec<u8>) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        std::thread::spawn(move || {
            if let Err(error) = write_clipboard(width, height, rgba) {
                eprintln!("screenshot: cannot copy to the clipboard: {error}");
            }
        });
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        write_clipboard(width, height, rgba)
    }
}

fn write_clipboard(width: u32, height: u32, rgba: Vec<u8>) -> Result<(), String> {
    let image = arboard::ImageData {
        width: width as usize,
        height: height as usize,
        bytes: Cow::Owned(rgba),
    };
    let mut clipboard =
        arboard::Clipboard::new().map_err(|error| format!("无法访问剪贴板：{error}"))?;
    #[cfg(target_os = "linux")]
    {
        use arboard::SetExtLinux;
        clipboard
            .set()
            .wait()
            .image(image)
            .map_err(|error| format!("无法写入剪贴板：{error}"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        clipboard
            .set_image(image)
            .map_err(|error| format!("无法写入剪贴板：{error}"))
    }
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
    use super::{
        bmp_header, bmp_pixel_size, bmp_skeleton, canonical_shortcut, clamp_crop, clip_to_monitor,
        composite_overlay, crop_bgra, map_to_frame, overlay_stage_size, parse_crop_request,
        scale_window_rects, CropRect, WindowRect, CROP_HEADER, DEFAULT_SCREENSHOT_SHORTCUT,
    };

    #[cfg(windows)]
    use super::blit_dib_to_dc;

    #[test]
    fn bmp_header_describes_a_32bit_top_down_image() {
        let header = bmp_header(4, 2);
        assert_eq!(&header[0..2], b"BM");
        assert_eq!(
            u32::from_le_bytes(header[2..6].try_into().unwrap()),
            54 + 4 * 2 * 4
        );
        assert_eq!(u32::from_le_bytes(header[10..14].try_into().unwrap()), 54);
        assert_eq!(u32::from_le_bytes(header[14..18].try_into().unwrap()), 40);
        assert_eq!(i32::from_le_bytes(header[18..22].try_into().unwrap()), 4);
        assert_eq!(i32::from_le_bytes(header[22..26].try_into().unwrap()), -2);
        assert_eq!(u16::from_le_bytes(header[26..28].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(header[28..30].try_into().unwrap()), 32);
        assert_eq!(u32::from_le_bytes(header[30..34].try_into().unwrap()), 0);
        assert_eq!(u32::from_le_bytes(header[34..38].try_into().unwrap()), 32);
    }

    #[test]
    fn clips_window_rects_to_the_monitor() {
        assert_eq!(
            clip_to_monitor(-40, -20, 200, 150, 0, 0, 1920, 1080, 0),
            Some(WindowRect {
                x: 0,
                y: 0,
                width: 200,
                height: 150,
                z: 0,
            })
        );
        assert_eq!(
            clip_to_monitor(1800, 1000, 2100, 1300, 0, 0, 1920, 1080, 3),
            Some(WindowRect {
                x: 1800,
                y: 1000,
                width: 120,
                height: 80,
                z: 3,
            })
        );
        // Entirely off-monitor, or smaller than the aimable edge, is dropped.
        assert_eq!(
            clip_to_monitor(5000, 0, 5100, 100, 0, 0, 1920, 1080, 0),
            None
        );
        assert_eq!(clip_to_monitor(10, 10, 12, 50, 0, 0, 1920, 1080, 0), None);
    }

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

    /// `SetDIBitsToDevice` must keep the top-down pixel order `capture_bmp`
    /// writes, otherwise the frozen desktop would be revealed upside down.
    #[cfg(windows)]
    #[test]
    fn blits_the_top_down_dib_in_screen_order() {
        use std::{ffi::c_void, mem::size_of, slice};

        use windows::Win32::Graphics::Gdi::{
            CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
            SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
        };

        let mut bmp = bmp_skeleton(2, 2);
        // Top row: blue, green. Bottom row: red, white (BGRA).
        bmp.extend_from_slice(&[255, 0, 0, 0, 0, 255, 0, 0, 0, 0, 255, 0, 255, 255, 255, 0]);

        unsafe {
            let screen = GetDC(None);
            assert!(!screen.is_invalid());
            let memory = CreateCompatibleDC(Some(screen));
            assert!(!memory.is_invalid());
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: 2,
                    biHeight: -2,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    biSizeImage: 2 * 2 * 4,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let dib = CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0)
                .expect("destination DIB");
            assert!(!bits.is_null());
            let previous = SelectObject(memory, HGDIOBJ(dib.0));
            blit_dib_to_dc(memory, &bmp).expect("blit");

            let painted = slice::from_raw_parts(bits as *const u8, 16);
            for (actual, expected) in painted.chunks_exact(4).zip(bmp[54..].chunks_exact(4)) {
                // GDI leaves the alpha byte alone, so only the colour matters.
                assert_eq!(&actual[..3], &expected[..3]);
            }

            let _ = SelectObject(memory, previous);
            let _ = DeleteObject(HGDIOBJ(dib.0));
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
        }
    }

    fn rect(x: u32, y: u32, width: u32, height: u32) -> CropRect {
        CropRect {
            x,
            y,
            width,
            height,
        }
    }

    /// A 3x2 top-down BGRA BMP (54-byte header) with distinct, row-ordered
    /// pixels, laid out exactly like `capture_bmp` produces.
    fn sample_frame() -> Vec<u8> {
        let mut bmp = bmp_skeleton(3, 2);
        for index in 0..6u8 {
            // B, G, R, and GDI's zero alpha.
            bmp.extend_from_slice(&[10 + index, 20 + index, 30 + index, 0]);
        }
        bmp
    }

    fn request_body(rect: CropRect, overlay: &[u8]) -> Vec<u8> {
        let mut body = Vec::with_capacity(CROP_HEADER + overlay.len());
        for value in [rect.x, rect.y, rect.width, rect.height] {
            body.extend_from_slice(&value.to_le_bytes());
        }
        body.extend_from_slice(overlay);
        body
    }

    #[test]
    fn crops_bgra_rows_and_forces_opaque_alpha() {
        let bmp = sample_frame();
        // Second row, last two columns: the row offset must follow the frame
        // width, not the crop width.
        let rgba = crop_bgra(&bmp, 3, 2, rect(1, 1, 2, 1)).unwrap();
        assert_eq!(rgba.len(), 2 * 4);
        // BGRA index 4 and 5 become RGB 34/24/14 and 35/25/15, alpha forced 255.
        assert_eq!(&rgba[0..4], &[34, 24, 14, 0xFF]);
        assert_eq!(&rgba[4..8], &[35, 25, 15, 0xFF]);
    }

    #[test]
    fn rejects_a_truncated_frame() {
        let mut bmp = sample_frame();
        bmp.truncate(bmp.len() - 4);
        assert!(crop_bgra(&bmp, 3, 2, rect(0, 0, 3, 2)).is_err());
    }

    #[test]
    fn clamps_crop_rectangles_onto_the_frame() {
        // Fully inside: unchanged.
        assert_eq!(
            clamp_crop(rect(1, 1, 2, 1), 3, 2).unwrap(),
            rect(1, 1, 2, 1)
        );
        // Hanging off the bottom-right corner is trimmed, not rejected.
        assert_eq!(
            clamp_crop(rect(2, 1, 10, 10), 3, 2).unwrap(),
            rect(2, 1, 1, 1)
        );
        // Entirely outside still yields the last pixel instead of an empty crop.
        assert_eq!(
            clamp_crop(rect(90, 90, 4, 4), 3, 2).unwrap(),
            rect(2, 1, 1, 1)
        );
        // A frame without pixels cannot be cropped.
        assert!(clamp_crop(rect(0, 0, 1, 1), 0, 2).is_err());
        assert!(clamp_crop(rect(0, 0, 1, 1), 2, 0).is_err());
    }

    #[test]
    fn composites_overlay_pixels_alpha_over() {
        let mut crop = vec![0u8, 0, 255, 255, 10, 20, 30, 255];
        // Opaque red over the first pixel, fully transparent over the second.
        let overlay = [255u8, 0, 0, 255, 99, 99, 99, 0];
        composite_overlay(&mut crop, &overlay).unwrap();
        assert_eq!(&crop[0..4], &[255, 0, 0, 255]);
        assert_eq!(&crop[4..8], &[10, 20, 30, 255]);

        // Half-transparent red: (255 * 128 + 0 * 127) / 255 ~= 128, and the
        // untouched green stays, because only the overlaid channels blend.
        let mut half = vec![0u8, 0, 255, 255];
        composite_overlay(&mut half, &[255, 0, 0, 128]).unwrap();
        assert_eq!(half, vec![128, 0, 127, 255]);
    }

    #[test]
    fn rejects_an_overlay_that_does_not_match_the_crop() {
        let mut crop = vec![0u8; 4];
        assert!(composite_overlay(&mut crop, &[0u8; 8]).is_err());
    }

    #[test]
    fn parses_the_crop_header_and_optional_overlay() {
        let plain = request_body(rect(4, 5, 2, 3), &[]);
        let (parsed, overlay) = parse_crop_request(&plain).unwrap();
        assert_eq!(parsed, rect(4, 5, 2, 3));
        assert!(overlay.is_none());

        let layer = vec![7u8; 2 * 3 * 4];
        let body = request_body(parsed, &layer);
        let (parsed, overlay) = parse_crop_request(&body).unwrap();
        assert_eq!(parsed, rect(4, 5, 2, 3));
        assert_eq!(overlay, Some(layer.as_slice()));
    }

    #[test]
    fn rejects_malformed_crop_requests() {
        // Shorter than the fixed header.
        assert!(parse_crop_request(&[0u8; CROP_HEADER - 1]).is_err());
        // Zero width or height.
        assert!(parse_crop_request(&request_body(rect(0, 0, 0, 4), &[])).is_err());
        assert!(parse_crop_request(&request_body(rect(0, 0, 4, 0), &[])).is_err());
        // Overlay payload that does not match width * height * 4.
        assert!(parse_crop_request(&request_body(rect(0, 0, 2, 2), &[0u8; 15])).is_err());
        assert!(parse_crop_request(&request_body(rect(0, 0, 2, 2), &[0u8; 17])).is_err());
        // Exactly w * h * 4 is accepted.
        assert!(parse_crop_request(&request_body(rect(0, 0, 2, 2), &[0u8; 16])).is_ok());
    }

    #[test]
    fn scale_window_rects_maps_points_onto_retina_pixels() {
        let rects = vec![WindowRect {
            x: 100,
            y: 50,
            width: 200,
            height: 100,
            z: 0,
        }];
        assert_eq!(
            scale_window_rects(rects.clone(), 1512, 982, 1512, 982),
            rects
        );
        assert_eq!(
            scale_window_rects(rects, 1512, 982, 3024, 1964),
            vec![WindowRect {
                x: 200,
                y: 100,
                width: 400,
                height: 200,
                z: 0,
            }]
        );
    }

    #[test]
    fn retina_overlay_keeps_logical_points_separate_from_frame_pixels() {
        // 14" MacBook: 1512×982 points, 3024×1964 native pixels.
        let size = overlay_stage_size(1512, 982, 3024, 1964);
        if cfg!(target_os = "macos") {
            assert_eq!(size, (1512, 982));
        } else {
            assert_eq!(size, (3024, 1964));
        }
        assert_eq!(map_to_frame(100, 50, 1512, 982, 3024, 1964), (200, 100));
        assert_eq!(map_to_frame(0, 0, 1920, 1080, 1920, 1080), (0, 0));
        let bmp = bmp_skeleton(3024, 1964);
        assert_eq!(bmp_pixel_size(&bmp), Some((3024, 1964)));
    }
}
