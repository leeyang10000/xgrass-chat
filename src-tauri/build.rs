fn main() {
    #[cfg(windows)]
    protect_profile_integrity();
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
