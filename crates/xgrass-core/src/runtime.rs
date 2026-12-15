//! First-run Python/Node runtime under `data_dir/runtime`.
//!
//! The desktop app does not bundle interpreters. On the first launch it
//! installs the official standalone `uv`, a CPython environment with the
//! document libraries, Node LTS, a static `ffmpeg` and a portable `git`. Shells
//! and the `read` tool share this layout, so the model can call `python`, `node`,
//! `ffmpeg`, `git` and `uv` directly.
//!
//! A failed install only logs: the app still starts, and document extraction
//! reports a clear "runtime not ready" error until a later attempt succeeds.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use tracing::{info, warn};
use xgrass_harness::host::RuntimePaths;

/// Bump when the layout or pinned packages change; an older marker reruns the
/// setup.
pub const RUNTIME_VERSION: &str = "3";

/// Document libraries, pinned so a later upstream release cannot break the
/// extractor between app starts.
pub const PYTHON_PACKAGES: &[&str] = &[
    "pypdf==5.1.0",
    "python-docx==1.1.2",
    "openpyxl==3.1.5",
    "python-pptx==1.0.2",
];

pub const PYTHON_VERSION: &str = "3.12";

/// Static ffmpeg shipped as a platform wheel (Windows / macOS / Linux, x64 and
/// arm64). Pinned for the same reason as the document libraries; the binary is
/// copied out of the wheel into `runtime/ffmpeg` so `ffmpeg` is a plain command.
pub const FFMPEG_PACKAGE: &str = "imageio-ffmpeg==0.6.0";

/// Pinned Git for Windows / dugite-native release. `latest` would silently
/// change the archive between app starts; bump these together with
/// [`RUNTIME_VERSION`] when upgrading.
pub const GIT_WINDOWS_RELEASE: &str = "v2.47.1.windows.1";
pub const GIT_WINDOWS_VERSION: &str = "2.47.1";
pub const GIT_DUGITE_RELEASE: &str = "v2.56.1-1";
pub const GIT_DUGITE_VERSION: &str = "v2.56.1-43cd244";

/// Directories under `data_dir/runtime`.
#[derive(Debug, Clone)]
pub struct RuntimeLayout {
    pub root: PathBuf,
    pub uv_dir: PathBuf,
    pub venv_dir: PathBuf,
    pub node_dir: PathBuf,
    pub ffmpeg_dir: PathBuf,
    pub git_dir: PathBuf,
    pub python_install_dir: PathBuf,
}

impl RuntimeLayout {
    /// Layout for one application data directory.
    pub fn for_data_dir(data_dir: &Path) -> Self {
        let root = data_dir.join("runtime");
        Self {
            uv_dir: root.join("uv"),
            venv_dir: root.join("venv"),
            node_dir: root.join("node"),
            ffmpeg_dir: root.join("ffmpeg"),
            git_dir: root.join("git"),
            python_install_dir: root.join("python"),
            root,
        }
    }

    /// Marker written after a complete install.
    pub fn marker(&self) -> PathBuf {
        self.root.join(".ready")
    }

    /// The venv interpreter.
    pub fn python(&self) -> PathBuf {
        if cfg!(windows) {
            self.venv_dir.join("Scripts").join("python.exe")
        } else {
            self.venv_dir.join("bin").join("python")
        }
    }

    fn venv_bin_dir(&self) -> PathBuf {
        if cfg!(windows) {
            self.venv_dir.join("Scripts")
        } else {
            self.venv_dir.join("bin")
        }
    }

    /// Paths handed to shells and the `read` tool.
    pub fn paths(&self) -> RuntimePaths {
        RuntimePaths {
            python: Some(self.python()),
            bin_dirs: vec![
                self.uv_dir.clone(),
                self.venv_bin_dir(),
                self.node_dir.clone(),
                self.node_dir.join("bin"),
                self.ffmpeg_dir.clone(),
                self.git_dir.clone(),
                self.git_dir.join("bin"),
                self.git_dir.join("cmd"),
            ],
            virtual_env: Some(self.venv_dir.clone()),
        }
    }

    /// Whether the marker matches the current layout version.
    pub fn is_ready(&self) -> bool {
        fs::read_to_string(self.marker())
            .map(|value| value.trim() == RUNTIME_VERSION)
            .unwrap_or(false)
    }
}

/// Start first-run setup in the background. Safe to call on every startup;
/// a ready marker makes it a no-op.
pub fn spawn_ensure(data_dir: PathBuf) {
    // Unit tests construct many `ChatService`s in parallel. Each would otherwise
    // `spawn_blocking` a full uv/Python/Node install and starve the sandbox
    // setup that also needs the blocking pool, so tests hang for minutes.
    if cfg!(test) {
        return;
    }
    if std::env::var("XGRASS_SKIP_RUNTIME")
        .ok()
        .is_some_and(|value| !value.trim().is_empty() && value.trim() != "0")
    {
        return;
    }
    let layout = RuntimeLayout::for_data_dir(&data_dir);
    if layout.is_ready() {
        return;
    }
    if let Err(error) = tokio::runtime::Handle::try_current() {
        warn!("runtime: no async context for first-run setup: {error}");
        return;
    }
    tokio::task::spawn_blocking(move || match ensure_runtime(&layout) {
        Ok(()) => info!(root = %layout.root.display(), "runtime is ready"),
        Err(error) => warn!("runtime setup failed: {error}"),
    });
}

/// Install or refresh the runtime. Blocking; run it from a blocking task.
pub fn ensure_runtime(layout: &RuntimeLayout) -> Result<(), String> {
    if layout.is_ready() {
        return Ok(());
    }
    fs::create_dir_all(&layout.root)
        .map_err(|error| format!("create {}: {error}", layout.root.display()))?;
    // One process owns the install. A second launch sees the lock and skips;
    // the marker written by the owner reaches it on the next start.
    let lock_path = layout.root.join(".install.lock");
    let mut lock_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lock_path);
    if matches!(&lock_file, Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists)
        && lock_is_stale(&lock_path)
    {
        // A crashed earlier install must not disable the runtime forever.
        let _ = fs::remove_file(&lock_path);
        lock_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path);
    }
    let lock = match lock_file {
        Ok(file) => InstallLock {
            path: lock_path.clone(),
            _file: file,
        },
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            info!("runtime: install already in progress");
            return Ok(());
        }
        Err(error) => return Err(format!("create {}: {error}", lock_path.display())),
    };
    let result = install(layout);
    drop(lock);
    result
}

/// Download and install uv, the Python venv, document packages and Node.
fn install(layout: &RuntimeLayout) -> Result<(), String> {
    let uv = ensure_uv(layout)?;
    ensure_python(layout, &uv)?;
    ensure_node(layout)?;
    ensure_ffmpeg(layout, &uv)?;
    // Git backs workspace change summaries; a failed download only logs (via
    // `spawn_ensure`) and leaves the marker unwritten so a later launch
    // retries, while change summaries fall back to file-tool captures.
    ensure_git(layout)?;
    fs::write(layout.marker(), RUNTIME_VERSION)
        .map_err(|error| format!("write runtime marker: {error}"))?;
    Ok(())
}

struct InstallLock {
    path: PathBuf,
    _file: fs::File,
}

impl Drop for InstallLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn lock_is_stale(path: &Path) -> bool {
    const STALE_AFTER: Duration = Duration::from_secs(6 * 60 * 60);
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|age| age > STALE_AFTER)
}

fn install_uv(layout: &RuntimeLayout) -> Result<PathBuf, String> {
    let triple = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        ("windows", "aarch64") => "aarch64-pc-windows-msvc",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        (os, arch) => return Err(format!("unsupported platform for uv: {os}/{arch}")),
    };
    let extension = if cfg!(windows) { "zip" } else { "tar.gz" };
    let url =
        format!("https://github.com/astral-sh/uv/releases/latest/download/uv-{triple}.{extension}");
    fs::create_dir_all(&layout.uv_dir)
        .map_err(|error| format!("create {}: {error}", layout.uv_dir.display()))?;
    let archive = layout.root.join(format!("uv-download.{extension}"));
    download(&url, &archive)?;
    extract(&archive, &layout.uv_dir)?;
    let _ = fs::remove_file(&archive);
    flatten_single_dir(&layout.uv_dir)?;
    find_executable(&layout.uv_dir, "uv")
        .ok_or_else(|| format!("uv binary missing after extracting {url}"))
}

fn ensure_uv(layout: &RuntimeLayout) -> Result<PathBuf, String> {
    if let Some(uv) = find_executable(&layout.uv_dir, "uv") {
        return Ok(uv);
    }
    install_uv(layout)
}

fn ensure_python(layout: &RuntimeLayout, uv: &Path) -> Result<(), String> {
    let python = layout.python();
    let cache = layout.root.join("cache").to_string_lossy().into_owned();
    if !python.is_file() {
        let install = layout.python_install_dir.to_string_lossy().into_owned();
        run(
            uv,
            &["python", "install", PYTHON_VERSION],
            &[
                ("UV_PYTHON_INSTALL_DIR", install.as_str()),
                ("UV_CACHE_DIR", cache.as_str()),
                ("UV_NO_PROGRESS", "1"),
            ],
        )?;
        let venv = layout.venv_dir.to_string_lossy().into_owned();
        run(
            uv,
            &["venv", "--python", PYTHON_VERSION, venv.as_str()],
            &[
                ("UV_PYTHON_INSTALL_DIR", install.as_str()),
                ("UV_CACHE_DIR", cache.as_str()),
                ("UV_NO_PROGRESS", "1"),
            ],
        )?;
    }
    if !python.is_file() {
        return Err(format!("venv interpreter missing at {}", python.display()));
    }
    let python_arg = python.to_string_lossy().into_owned();
    let mut args: Vec<&str> = vec!["pip", "install", "--python", python_arg.as_str()];
    args.extend(PYTHON_PACKAGES.iter().copied());
    run(
        uv,
        &args,
        &[
            ("UV_CACHE_DIR", cache.as_str()),
            ("UV_NO_PROGRESS", "1"),
            ("VIRTUAL_ENV", layout.venv_dir.to_string_lossy().as_ref()),
        ],
    )
}

fn ensure_node(layout: &RuntimeLayout) -> Result<(), String> {
    if find_executable(&layout.node_dir, "node").is_some() {
        return Ok(());
    }
    let version = latest_node_lts()?;
    let (archive_name, extension) = node_archive_name(&version)?;
    let url = format!("https://nodejs.org/dist/v{version}/{archive_name}");
    fs::create_dir_all(&layout.node_dir)
        .map_err(|error| format!("create {}: {error}", layout.node_dir.display()))?;
    let archive = layout.root.join(format!("node-download.{extension}"));
    download(&url, &archive)?;
    extract(&archive, &layout.node_dir)?;
    let _ = fs::remove_file(&archive);
    flatten_single_dir(&layout.node_dir)?;
    if find_executable(&layout.node_dir, "node").is_none() {
        return Err(format!("node binary missing after extracting {url}"));
    }
    Ok(())
}

fn ffmpeg_file_name() -> &'static str {
    if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    }
}

/// Install a static ffmpeg for the current platform. The `imageio-ffmpeg`
/// wheel carries the binary for Windows, macOS and Linux (x64 / arm64), so the
/// same code path works everywhere uv works. The binary is copied to
/// `runtime/ffmpeg/ffmpeg[.exe]`, which is on the shell `PATH`.
fn ensure_ffmpeg(layout: &RuntimeLayout, uv: &Path) -> Result<(), String> {
    let target = layout.ffmpeg_dir.join(ffmpeg_file_name());
    if target.is_file() {
        return Ok(());
    }
    let python = layout.python();
    if !python.is_file() {
        return Err(format!("venv interpreter missing at {}", python.display()));
    }
    let python_arg = python.to_string_lossy().into_owned();
    let cache = layout.root.join("cache").to_string_lossy().into_owned();
    run(
        uv,
        &[
            "pip",
            "install",
            "--python",
            python_arg.as_str(),
            FFMPEG_PACKAGE,
        ],
        &[
            ("UV_CACHE_DIR", cache.as_str()),
            ("UV_NO_PROGRESS", "1"),
            ("VIRTUAL_ENV", layout.venv_dir.to_string_lossy().as_ref()),
        ],
    )?;
    let printed = run_capture(
        &python,
        &[
            "-c",
            "import imageio_ffmpeg; print(imageio_ffmpeg.get_ffmpeg_exe())",
        ],
    )?;
    let source = PathBuf::from(printed.lines().last().unwrap_or("").trim());
    if !source.is_file() {
        return Err(format!(
            "ffmpeg binary missing after installing {FFMPEG_PACKAGE}: {}",
            source.display()
        ));
    }
    fs::create_dir_all(&layout.ffmpeg_dir)
        .map_err(|error| format!("create {}: {error}", layout.ffmpeg_dir.display()))?;
    // Copy to a temp name first so an interrupted copy never leaves a
    // truncated `ffmpeg` that later runs would treat as installed.
    let partial = layout
        .ffmpeg_dir
        .join(format!("{}.part", ffmpeg_file_name()));
    fs::copy(&source, &partial).map_err(|error| {
        format!(
            "copy {} to {}: {error}",
            source.display(),
            partial.display()
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&partial, fs::Permissions::from_mode(0o755))
            .map_err(|error| format!("chmod {}: {error}", partial.display()))?;
    }
    fs::rename(&partial, &target).map_err(|error| {
        format!(
            "move {} to {}: {error}",
            partial.display(),
            target.display()
        )
    })?;
    Ok(())
}

#[cfg_attr(not(test), allow(dead_code))]
fn git_file_name() -> &'static str {
    if cfg!(windows) {
        "git.exe"
    } else {
        "git"
    }
}

/// Install a portable git for the current platform under `runtime/git`.
/// Windows uses the official MinGit zip (`cmd/git.exe`); macOS and Linux use
/// dugite-native's `bin/git` tarball so the system `/usr/bin/git` Xcode stub is
/// never relied on. The binary is already on the shell `PATH` through
/// [`RuntimeLayout::paths`].
fn ensure_git(layout: &RuntimeLayout) -> Result<(), String> {
    if find_executable(&layout.git_dir, "git").is_some() {
        return Ok(());
    }
    let url = git_archive_url()?;
    fs::create_dir_all(&layout.git_dir)
        .map_err(|error| format!("create {}: {error}", layout.git_dir.display()))?;
    let extension = if cfg!(windows) { "zip" } else { "tar.gz" };
    let archive = layout.root.join(format!("git-download.{extension}"));
    download(&url, &archive)?;
    extract(&archive, &layout.git_dir)?;
    let _ = fs::remove_file(&archive);
    flatten_single_dir(&layout.git_dir)?;
    if find_executable(&layout.git_dir, "git").is_none() {
        return Err(format!("git binary missing after extracting {url}"));
    }
    Ok(())
}

/// Pinned download URL for the current platform's portable git archive.
fn git_archive_url() -> Result<String, String> {
    if cfg!(windows) {
        let asset = match std::env::consts::ARCH {
            "x86_64" => format!("MinGit-{GIT_WINDOWS_VERSION}-64-bit.zip"),
            "aarch64" => format!("MinGit-{GIT_WINDOWS_VERSION}-arm64.zip"),
            arch => return Err(format!("unsupported architecture for git: {arch}")),
        };
        return Ok(format!(
            "https://github.com/git-for-windows/git/releases/download/{GIT_WINDOWS_RELEASE}/{asset}"
        ));
    }
    let platform = match std::env::consts::OS {
        "macos" => "macOS",
        "linux" => "ubuntu",
        os => return Err(format!("unsupported platform for git: {os}")),
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        arch => return Err(format!("unsupported architecture for git: {arch}")),
    };
    Ok(format!(
        "https://github.com/desktop/dugite-native/releases/download/{GIT_DUGITE_RELEASE}/dugite-native-{GIT_DUGITE_VERSION}-{platform}-{arch}.tar.gz"
    ))
}

fn latest_node_lts() -> Result<String, String> {
    let response = http_client()?
        .get("https://nodejs.org/dist/index.json")
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| format!("fetch Node release index: {error}"))?;
    let entries: serde_json::Value = response
        .json()
        .map_err(|error| format!("parse Node release index: {error}"))?;
    entries
        .as_array()
        .and_then(|releases| {
            releases.iter().find_map(|release| {
                let lts = release.get("lts")?.as_str()?;
                if lts.is_empty() {
                    return None;
                }
                release
                    .get("version")?
                    .as_str()
                    .map(|version| version.trim_start_matches('v').to_string())
            })
        })
        .ok_or_else(|| "Node release index has no LTS entry".to_string())
}

fn node_archive_name(version: &str) -> Result<(String, &'static str), String> {
    let platform = match std::env::consts::OS {
        "windows" => "win",
        "macos" => "darwin",
        "linux" => "linux",
        os => return Err(format!("unsupported platform for Node: {os}")),
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        arch => return Err(format!("unsupported architecture for Node: {arch}")),
    };
    let extension = if cfg!(windows) { "zip" } else { "tar.gz" };
    let name = format!("node-v{version}-{platform}-{arch}.{extension}");
    Ok((name, extension))
}

pub(crate) fn find_executable(dir: &Path, name: &str) -> Option<PathBuf> {
    let file_name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    let direct = dir.join(&file_name);
    if direct.is_file() {
        return Some(direct);
    }
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_executable(&path, name) {
                return Some(found);
            }
        } else if entry.file_name().to_string_lossy() == file_name {
            return Some(path);
        }
    }
    None
}

/// Ensure the bundled Node runtime exists and return its binary. Used by the
/// browser installer before `npm` can run.
pub(crate) fn ensure_node_runtime(layout: &RuntimeLayout) -> Result<PathBuf, String> {
    ensure_node(layout)?;
    find_executable(&layout.node_dir, "node").ok_or_else(|| {
        format!(
            "node binary missing under {} after the runtime install",
            layout.node_dir.display()
        )
    })
}

/// Find an exact file name anywhere under `dir` (used for the npm CLI entry,
/// whose path differs between Windows and Unix Node archives).
pub(crate) fn find_named_file(dir: &Path, file_name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_named_file(&path, file_name) {
                return Some(found);
            }
        } else if entry.file_name().to_string_lossy() == file_name {
            return Some(path);
        }
    }
    None
}

/// Archives usually contain one top-level directory. Move its entries up so
/// `uv` / `node` sit directly under the layout directory.
fn flatten_single_dir(dir: &Path) -> Result<(), String> {
    let entries: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|error| format!("read {}: {error}", dir.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    if entries.len() != 1 || !entries[0].is_dir() {
        return Ok(());
    }
    let inner = &entries[0];
    let children: Vec<PathBuf> = fs::read_dir(inner)
        .map_err(|error| format!("read {}: {error}", inner.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    for child in children {
        let Some(name) = child.file_name() else {
            continue;
        };
        let target = dir.join(name);
        if target.exists() {
            continue;
        }
        fs::rename(&child, &target).map_err(|error| {
            format!("move {} to {}: {error}", child.display(), target.display())
        })?;
    }
    let _ = fs::remove_dir(inner);
    Ok(())
}

fn http_client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent("xgrass-chat-runtime")
        .timeout(Duration::from_secs(900))
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .map_err(|error| format!("build HTTP client: {error}"))
}

fn download(url: &str, destination: &Path) -> Result<(), String> {
    info!(%url, path = %destination.display(), "runtime: downloading");
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("create {}: {error}", parent.display()))?;
    }
    let mut response = http_client()?
        .get(url)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| format!("download {url}: {error}"))?;
    let mut file = fs::File::create(destination)
        .map_err(|error| format!("create {}: {error}", destination.display()))?;
    std::io::copy(&mut response, &mut file)
        .map_err(|error| format!("write {}: {error}", destination.display()))?;
    file.flush()
        .map_err(|error| format!("flush {}: {error}", destination.display()))?;
    Ok(())
}

fn extract(archive: &Path, destination: &Path) -> Result<(), String> {
    fs::create_dir_all(destination)
        .map_err(|error| format!("create {}: {error}", destination.display()))?;
    let archive_arg = archive.to_string_lossy().into_owned();
    let mut command = Command::new("tar");
    if archive.extension().and_then(|value| value.to_str()) == Some("zip") {
        command.arg("-xf");
    } else {
        command.arg("-xzf");
    }
    command
        .arg(&archive_arg)
        .arg("-C")
        .arg(destination)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = command
        .output()
        .map_err(|error| format!("run tar for {}: {error}", archive.display()))?;
    if output.status.success() {
        return Ok(());
    }
    #[cfg(windows)]
    if archive.extension().and_then(|value| value.to_str()) == Some("zip") {
        // Very old Windows images lack bsdtar's zip support in PATH; the
        // PowerShell fallback still unpacks the official archives.
        let script = format!(
            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            archive.display(),
            destination.display()
        );
        let mut fallback = Command::new("powershell.exe");
        fallback
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &script,
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());
        use std::os::windows::process::CommandExt;
        fallback.creation_flags(0x0800_0000);
        let fallback_output = fallback
            .output()
            .map_err(|error| format!("run PowerShell Expand-Archive: {error}"))?;
        if fallback_output.status.success() {
            return Ok(());
        }
        return Err(format!(
            "extract {} failed: {}",
            archive.display(),
            String::from_utf8_lossy(&fallback_output.stderr).trim()
        ));
    }
    Err(format!(
        "extract {} failed: {}",
        archive.display(),
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

fn run(program: &Path, args: &[&str], env: &[(&str, &str)]) -> Result<(), String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .envs(env.iter().copied())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = command
        .output()
        .map_err(|error| format!("run {}: {error}", program.display()))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = if stderr.trim().is_empty() {
        stdout.trim()
    } else {
        stderr.trim()
    };
    Err(format!(
        "{} {} failed: {detail}",
        program.display(),
        args.join(" ")
    ))
}

/// Run a program and return its stdout. Used to ask the venv interpreter where
/// a wheel put its binary.
fn run_capture(program: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new(program);
    command
        .args(args)
        // `imageio-ffmpeg` honours this override; ignore it so we always copy
        // the binary that the wheel itself ships.
        .env_remove("IMAGEIO_FFMPEG_EXE")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = command
        .output()
        .map_err(|error| format!("run {}: {error}", program.display()))?;
    if !output.status.success() {
        return Err(format!(
            "{} {} failed: {}",
            program.display(),
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("xgrass-runtime-{}", Uuid::new_v4()))
    }

    #[test]
    fn layout_points_at_the_managed_environment() {
        let data_dir = temp_dir();
        let layout = RuntimeLayout::for_data_dir(&data_dir);
        assert_eq!(layout.root, data_dir.join("runtime"));
        assert_eq!(layout.marker(), data_dir.join("runtime").join(".ready"));
        let paths = layout.paths();
        assert_eq!(paths.python.as_deref(), Some(layout.python().as_path()));
        assert!(paths.bin_dirs.contains(&layout.uv_dir));
        assert!(paths.bin_dirs.contains(&layout.ffmpeg_dir));
        assert_eq!(layout.ffmpeg_dir, data_dir.join("runtime").join("ffmpeg"));
        assert_eq!(layout.git_dir, data_dir.join("runtime").join("git"));
        assert!(paths.bin_dirs.contains(&layout.git_dir));
        assert!(paths.bin_dirs.contains(&layout.git_dir.join("bin")));
        assert!(paths.bin_dirs.contains(&layout.git_dir.join("cmd")));
        assert_eq!(RUNTIME_VERSION, "3");
        assert!(paths.bin_dirs.contains(&layout.venv_bin_dir()));
        assert_eq!(
            paths.virtual_env.as_deref(),
            Some(layout.venv_dir.as_path())
        );
        assert!(!layout.is_ready());
        fs::create_dir_all(&layout.root).unwrap();
        fs::write(layout.marker(), RUNTIME_VERSION).unwrap();
        assert!(layout.is_ready());
        let _ = fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn a_stale_marker_is_not_ready() {
        let data_dir = temp_dir();
        let layout = RuntimeLayout::for_data_dir(&data_dir);
        fs::create_dir_all(&layout.root).unwrap();
        fs::write(layout.marker(), "0").unwrap();
        assert!(!layout.is_ready());
        let _ = fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn ffmpeg_file_name_follows_the_platform() {
        assert_eq!(
            ffmpeg_file_name(),
            if cfg!(windows) {
                "ffmpeg.exe"
            } else {
                "ffmpeg"
            }
        );
        // The package must stay pinned so an upstream release cannot change
        // the binary between app starts.
        assert!(FFMPEG_PACKAGE.contains("=="));
    }

    #[test]
    fn git_file_name_and_pinned_release_follow_the_platform() {
        assert_eq!(
            git_file_name(),
            if cfg!(windows) { "git.exe" } else { "git" }
        );
        assert!(!GIT_WINDOWS_RELEASE.contains("latest"));
        assert!(!GIT_DUGITE_RELEASE.contains("latest"));
        let url = git_archive_url().unwrap();
        assert!(url.contains(GIT_WINDOWS_RELEASE) || url.contains(GIT_DUGITE_RELEASE));
    }

    #[test]
    fn git_is_skipped_when_the_binary_already_exists() {
        let data_dir = temp_dir();
        let layout = RuntimeLayout::for_data_dir(&data_dir);
        fs::create_dir_all(&layout.git_dir).unwrap();
        let binary = layout.git_dir.join(git_file_name());
        fs::write(&binary, b"stub").unwrap();
        assert_eq!(ensure_git(&layout).unwrap(), ());
        let _ = fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn node_archive_name_follows_the_platform() {
        let (name, extension) = node_archive_name("22.1.0").unwrap();
        assert!(name.starts_with("node-v22.1.0-"));
        assert!(name.ends_with(if cfg!(windows) { ".zip" } else { ".tar.gz" }));
        assert_eq!(extension, if cfg!(windows) { "zip" } else { "tar.gz" });
    }
}
