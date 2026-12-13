fn main() {
    #[cfg(windows)]
    protect_profile_integrity();
    // tauri-build only watches tauri.conf.json and capabilities/. Without
    // this, replacing an icon file does not re-run the build script, so the
    // exe keeps the old icon resource (taskbar / Explorer / window icon).
    for icon in [
        "icon.ico",
        "icon.png",
        "icon.icns",
        "32x32.png",
        "128x128.png",
        "128x128@2x.png",
        "tray.ico",
        "tray.png",
    ] {
        println!("cargo:rerun-if-changed=icons/{icon}");
    }
    tauri_build::build();
}

/// The workspace sandbox stamps a Low integrity label on the project tree so
/// sandboxed children can write. Cargo then links `xgrass-chat.exe` into that
/// tree, and Windows starts the host at Low IL. Explorer refuses
/// `Shell_NotifyIcon` from a lower IL (UIPI / ACCESS_DENIED). Stop the cargo
/// profile directory from inheriting that Low label *before* the linker
/// writes the exe, and do not force Medium — the host must match Explorer
/// (High on an elevated desktop).
#[cfg(windows)]
fn protect_profile_integrity() {
    use std::path::PathBuf;
    use std::process::Command;

    let Ok(out_dir) = std::env::var("OUT_DIR") else {
        return;
    };
    let out_dir = PathBuf::from(out_dir);
    // OUT_DIR = <target>/<profile>/build/<pkg>/out
    let Some(profile_dir) = out_dir.ancestors().nth(3) else {
        return;
    };
    let profile = profile_dir.to_string_lossy();
    let _ = Command::new("icacls")
        .args([profile.as_ref(), "/inheritance:d"])
        .output();
}
