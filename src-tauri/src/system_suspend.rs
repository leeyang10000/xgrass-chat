//! Watch for system sleep, wake and screen lock so TTS playback ends there
//! instead of resuming when the user comes back.

use std::sync::OnceLock;

type Handler = Box<dyn Fn() + Send + Sync>;

static HANDLER: OnceLock<Handler> = OnceLock::new();

/// Install the process-wide watcher. Call once from the main thread.
pub fn watch(app: &tauri::AppHandle, handler: impl Fn() + Send + Sync + 'static) {
    if HANDLER.set(Box::new(handler)).is_err() {
        return;
    }
    platform::install(app);
}

#[allow(dead_code)]
fn notify() {
    if let Some(handler) = HANDLER.get() {
        handler();
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::c_void;
    use std::ptr::{self, NonNull};

    use block2::RcBlock;
    use core_foundation::base::{CFIndex, TCFType};
    use core_foundation::dictionary::CFDictionaryRef;
    use core_foundation::string::{CFString, CFStringRef};
    use objc2_app_kit::{
        NSWorkspace, NSWorkspaceDidWakeNotification, NSWorkspaceSessionDidResignActiveNotification,
        NSWorkspaceWillSleepNotification,
    };
    use objc2_foundation::{NSNotification, NSNotificationCenter};

    const SCREEN_LOCKED: &str = "com.apple.screenIsLocked";
    /// AppKit holds distributed notifications back while the app is inactive
    /// unless delivery is immediate.
    const DELIVER_IMMEDIATELY: CFIndex = 4;

    type Center = *mut c_void;
    type Callback = extern "C" fn(Center, *mut c_void, CFStringRef, *const c_void, CFDictionaryRef);

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFNotificationCenterGetDistributedCenter() -> Center;
        fn CFNotificationCenterAddObserver(
            center: Center,
            observer: *const c_void,
            callback: Callback,
            name: CFStringRef,
            object: *const c_void,
            suspension_behavior: CFIndex,
        );
    }

    pub fn install(_app: &tauri::AppHandle) {
        observe_workspace(
            &NSWorkspace::sharedWorkspace().notificationCenter(),
            super::notify,
        );
        observe_distributed(
            unsafe { CFNotificationCenterGetDistributedCenter() },
            SCREEN_LOCKED,
            on_locked,
        );
    }

    extern "C" fn on_locked(
        _: Center,
        _: *mut c_void,
        _: CFStringRef,
        _: *const c_void,
        _: CFDictionaryRef,
    ) {
        super::notify();
    }

    fn observe_workspace(center: &NSNotificationCenter, handler: fn()) {
        let block = RcBlock::new(move |_: NonNull<NSNotification>| handler());
        // SAFETY: the names are AppKit constants and the block only calls a
        // plain function, so it may run on any thread.
        unsafe {
            for name in [
                NSWorkspaceWillSleepNotification,
                NSWorkspaceDidWakeNotification,
                NSWorkspaceSessionDidResignActiveNotification,
            ] {
                let observer = center.addObserverForName_object_queue_usingBlock(
                    Some(name),
                    None,
                    None,
                    &block,
                );
                // Observed for the life of the process.
                std::mem::forget(observer);
            }
        }
    }

    fn observe_distributed(center: Center, name: &'static str, callback: Callback) {
        if center.is_null() {
            return;
        }
        let name = CFString::from_static_string(name);
        // SAFETY: `center` is a live notification center and the observer is
        // never removed, so the static address stays valid.
        unsafe {
            CFNotificationCenterAddObserver(
                center,
                ptr::addr_of!(super::HANDLER).cast(),
                callback,
                name.as_concrete_TypeRef(),
                ptr::null(),
                DELIVER_IMMEDIATELY,
            );
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::atomic::{AtomicUsize, Ordering};

        extern "C" {
            fn CFNotificationCenterGetLocalCenter() -> Center;
            fn CFNotificationCenterPostNotification(
                center: Center,
                name: CFStringRef,
                object: *const c_void,
                user_info: CFDictionaryRef,
                deliver_immediately: u8,
            );
        }

        #[test]
        fn sleep_wake_and_session_switch_notify() {
            static HITS: AtomicUsize = AtomicUsize::new(0);
            let center = NSNotificationCenter::new();
            observe_workspace(&center, || {
                HITS.fetch_add(1, Ordering::SeqCst);
            });
            unsafe {
                for name in [
                    NSWorkspaceWillSleepNotification,
                    NSWorkspaceDidWakeNotification,
                    NSWorkspaceSessionDidResignActiveNotification,
                ] {
                    center.postNotificationName_object(name, None);
                }
                center.postNotificationName_object(
                    objc2_app_kit::NSWorkspaceDidActivateApplicationNotification,
                    None,
                );
            }
            assert_eq!(HITS.load(Ordering::SeqCst), 3);
        }

        #[test]
        fn lock_observer_receives_its_notification() {
            static HITS: AtomicUsize = AtomicUsize::new(0);
            extern "C" fn hit(
                _: Center,
                _: *mut c_void,
                _: CFStringRef,
                _: *const c_void,
                _: CFDictionaryRef,
            ) {
                HITS.fetch_add(1, Ordering::SeqCst);
            }
            // The local center keeps the test from signalling other apps.
            let center = unsafe { CFNotificationCenterGetLocalCenter() };
            observe_distributed(center, SCREEN_LOCKED, hit);
            let name = CFString::from_static_string(SCREEN_LOCKED);
            unsafe {
                CFNotificationCenterPostNotification(
                    center,
                    name.as_concrete_TypeRef(),
                    ptr::null(),
                    ptr::null(),
                    1,
                );
            }
            assert_eq!(HITS.load(Ordering::SeqCst), 1);
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;
    use std::ptr;

    use tauri::Manager;
    use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Power::{
        PowerRegisterSuspendResumeNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS,
    };
    use windows::Win32::System::RemoteDesktop::{
        WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
    };
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND, WM_NCDESTROY,
        WM_WTSSESSION_CHANGE, WTS_CONSOLE_DISCONNECT, WTS_REMOTE_DISCONNECT, WTS_SESSION_LOCK,
    };

    const SUBCLASS_ID: usize = 0x5854;

    pub fn install(app: &tauri::AppHandle) {
        // A callback registration also covers Modern Standby. It lives as
        // long as the process, so the parameters are leaked on purpose.
        let params = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(on_power),
            Context: ptr::null_mut(),
        }));
        let mut registration: *mut c_void = ptr::null_mut();
        let status = unsafe {
            PowerRegisterSuspendResumeNotification(
                DEVICE_NOTIFY_CALLBACK,
                HANDLE(ptr::from_mut(params).cast()),
                &mut registration,
            )
        };
        if status != ERROR_SUCCESS {
            eprintln!("power notification registration failed: {}", status.0);
        }

        let Some(window) = app.get_webview_window("main") else {
            return;
        };
        let Ok(raw) = window.hwnd() else {
            return;
        };
        let hwnd = HWND(raw.0);
        unsafe {
            if !SetWindowSubclass(hwnd, Some(session_proc), SUBCLASS_ID, 0).as_bool() {
                eprintln!("session notification subclass failed");
                return;
            }
            if let Err(error) = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) {
                eprintln!("session notification registration failed: {error}");
            }
        }
    }

    unsafe extern "system" fn on_power(
        _context: *const c_void,
        kind: u32,
        _setting: *const c_void,
    ) -> u32 {
        if matches!(kind, PBT_APMSUSPEND | PBT_APMRESUMEAUTOMATIC) {
            super::notify();
        }
        0
    }

    unsafe extern "system" fn session_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _subclass_id: usize,
        _ref_data: usize,
    ) -> LRESULT {
        match message {
            WM_WTSSESSION_CHANGE => {
                if matches!(
                    wparam.0 as u32,
                    WTS_SESSION_LOCK | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT
                ) {
                    super::notify();
                }
            }
            WM_NCDESTROY => unsafe {
                let _ = WTSUnRegisterSessionNotification(hwnd);
                let _ = RemoveWindowSubclass(hwnd, Some(session_proc), SUBCLASS_ID);
            },
            _ => {}
        }
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use zbus::blocking::{Connection, MessageIterator, Proxy};
    use zbus::zvariant::OwnedObjectPath;
    use zbus::MatchRule;

    const LOGIND: &str = "org.freedesktop.login1";
    const SESSION: &str = "org.freedesktop.login1.Session";

    pub fn install(_app: &tauri::AppHandle) {
        spawn(watch_sleep);
        spawn(watch_logind_lock);
        spawn(|| watch_screensaver("org.freedesktop.ScreenSaver"));
        spawn(|| watch_screensaver("org.gnome.ScreenSaver"));
    }

    fn spawn(watch: fn() -> zbus::Result<()>) {
        let _ = std::thread::Builder::new()
            .name("xgrass-suspend-watch".into())
            .spawn(move || {
                if let Err(error) = watch() {
                    eprintln!("suspend watcher stopped: {error}");
                }
            });
    }

    fn signals(conn: &Connection, interface: &str, member: &str) -> zbus::Result<MessageIterator> {
        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(interface)?
            .member(member)?
            .build();
        MessageIterator::for_match_rule(rule, conn, Some(8))
    }

    fn manager(conn: &Connection) -> zbus::Result<Proxy<'static>> {
        Proxy::new(
            conn,
            LOGIND,
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
        )
    }

    /// `PrepareForSleep` fires both before suspend and after resume.
    fn watch_sleep() -> zbus::Result<()> {
        let conn = Connection::system()?;
        for _ in manager(&conn)?.receive_signal("PrepareForSleep")? {
            super::notify();
        }
        Ok(())
    }

    fn watch_logind_lock() -> zbus::Result<()> {
        let conn = Connection::system()?;
        let path: OwnedObjectPath = manager(&conn)?.call("GetSession", &("auto",))?;
        let session = Proxy::new(&conn, LOGIND, path, SESSION)?;
        let mut locked = session.get_property::<bool>("LockedHint")?;
        for change in session.receive_property_changed::<bool>("LockedHint") {
            let Ok(now) = change.get() else { continue };
            if now && !locked {
                super::notify();
            }
            locked = now;
        }
        Ok(())
    }

    fn watch_screensaver(interface: &str) -> zbus::Result<()> {
        let conn = Connection::session()?;
        for message in signals(&conn, interface, "ActiveChanged")? {
            if message?.body().deserialize::<bool>().unwrap_or(false) {
                super::notify();
            }
        }
        Ok(())
    }
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
mod platform {
    pub fn install(_app: &tauri::AppHandle) {}
}
