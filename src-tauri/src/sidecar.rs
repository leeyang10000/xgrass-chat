//! Parent-managed `xgrass-harness` sidecar lifecycle.
//!
//! - Spawns only the sidecar child this process started (never a manually
//!   started instance).
//! - Parses the single `--ensure-key` ready line from a private stdout pipe,
//!   verifies protocol/port and `/api/meta` identity.
//! - Finite automatic retries on unexpected exit; explicit retry command.
//! - Graceful shutdown through the private stdin pipe, then a bounded tree kill.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::Notify;

pub const START_TIMEOUT: Duration = Duration::from_secs(15);
pub const MAX_AUTO_RETRIES: u32 = 3;

#[derive(Debug, Clone, Deserialize)]
struct ReadyLine {
    protocol_version: u32,
    harness_id: String,
    port: u16,
    token: String,
    token_kind: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SidecarInfo {
    pub status: String,
    pub origin: String,
    pub port: u16,
    pub token: String,
    pub token_kind: String,
    pub harness_id: String,
    pub protocol_version: u32,
    pub manage_token: Option<String>,
    pub error: Option<String>,
}

impl SidecarInfo {
    fn failed(status: &str, error: String) -> Self {
        Self {
            status: status.to_string(),
            origin: String::new(),
            port: 0,
            token: String::new(),
            token_kind: String::new(),
            harness_id: String::new(),
            protocol_version: 1,
            manage_token: None,
            error: Some(error),
        }
    }
}

struct OwnedChild {
    child: Child,
    stdin: ChildStdin,
    generation: u64,
    pid: Option<u32>,
}

pub struct SidecarManager {
    app: AppHandle,
    info: Mutex<SidecarInfo>,
    child: tokio::sync::Mutex<Option<OwnedChild>>,
    start_lock: tokio::sync::Mutex<()>,
    generation: AtomicU64,
    attempts: AtomicU32,
    shutting_down: AtomicBool,
    change: Arc<Notify>,
    preview_pipe: Mutex<Option<String>>,
}

impl SidecarManager {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            info: Mutex::new(SidecarInfo::failed("starting", String::new())),
            child: tokio::sync::Mutex::new(None),
            start_lock: tokio::sync::Mutex::new(()),
            generation: AtomicU64::new(0),
            attempts: AtomicU32::new(0),
            shutting_down: AtomicBool::new(false),
            change: Arc::new(Notify::new()),
            preview_pipe: Mutex::new(None),
        }
    }

    pub fn set_preview_pipe(&self, path: String) {
        if let Ok(mut slot) = self.preview_pipe.lock() {
            *slot = Some(path);
        }
    }

    pub fn info(&self) -> SidecarInfo {
        self.info
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_else(|_| SidecarInfo::failed("failed", "sidecar state lock poisoned".into()))
    }

    pub fn changed(&self) -> Arc<Notify> {
        Arc::clone(&self.change)
    }

    fn publish(&self, info: SidecarInfo) {
        if let Ok(mut slot) = self.info.lock() {
            *slot = info.clone();
        }
        let _ = self.app.emit("sidecar-status", &info);
        self.change.notify_waiters();
    }

    /// Start sidecar once during setup (verifies ready + meta).
    pub async fn start_initial(self: &Arc<Self>) -> SidecarInfo {
        self.attempts.store(0, Ordering::SeqCst);
        self.start_internal().await
    }

    /// Explicit retry from the UI or restart command.
    pub async fn restart(self: &Arc<Self>) -> SidecarInfo {
        self.stop_child().await;
        self.attempts.store(0, Ordering::SeqCst);
        self.shutting_down.store(false, Ordering::SeqCst);
        self.start_internal().await
    }

    async fn start_internal(self: &Arc<Self>) -> SidecarInfo {
        let _guard = self.start_lock.lock().await;
        if self.shutting_down.load(Ordering::SeqCst) {
            return self.info();
        }
        wait_for_sidecar_rebuild().await;
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.publish(SidecarInfo {
            status: "starting".into(),
            origin: String::new(),
            port: 0,
            token: String::new(),
            token_kind: String::new(),
            harness_id: String::new(),
            protocol_version: 1,
            manage_token: None,
            error: None,
        });

        let Some(binary) = resolve_sidecar_binary(&self.app) else {
            let info = SidecarInfo::failed(
                "failed",
                "找不到 xgrass-harness sidecar 可执行文件；请重新构建或安装应用".into(),
            );
            self.publish(info.clone());
            return info;
        };
        let manage_token = format!(
            "xgm_{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let mut command = Command::new(&binary);
        command
            .arg("--port")
            .arg("0")
            .arg("--ensure-key")
            .env("XGRASS_MANAGE_TOKEN", &manage_token)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(false);
        // TLS files only feed the optional LAN HTTPS side listener; the main
        // loopback listener stays plain HTTP for the WebView. Never pass --lan
        // here: the user toggles LAN discovery from Settings / Auth.
        match crate::lan_cert::app_lan_tls_dir(&self.app).and_then(|dir| {
            crate::lan_cert::ensure_lan_tls(&dir, &crate::lan_cert::current_lan_ipv4s())
        }) {
            Ok((cert, key)) => {
                command.env("XGRASS_TLS_CERT", cert);
                command.env("XGRASS_TLS_KEY", key);
            }
            Err(error) => {
                eprintln!("LAN TLS certificate unavailable; LAN toggle disabled: {error}");
            }
        }
        apply_resource_env(&self.app, &mut command);
        apply_onnxruntime_env(&self.app, &binary, &mut command);
        if let Ok(slot) = self.preview_pipe.lock() {
            if let Some(path) = slot.as_deref() {
                command.env("XGRASS_CUA_PREVIEW_PIPE", path);
            }
        }
        #[cfg(windows)]
        {
            // CREATE_NO_WINDOW: never flash a console window for the sidecar.
            command.creation_flags(0x0800_0000);
        }
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                let info = SidecarInfo::failed(
                    "failed",
                    format!("无法启动 xgrass-harness sidecar：{error}"),
                );
                self.publish(info.clone());
                self.schedule_auto_retry(generation);
                return info;
            }
        };
        let pid = child.id();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let stderr_tail = Arc::new(Mutex::new(String::new()));
        if let Some(stderr) = stderr {
            let tail = Arc::clone(&stderr_tail);
            tokio::spawn(async move {
                let mut reader = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    if let Ok(mut guard) = tail.lock() {
                        guard.push_str(&line);
                        guard.push('\n');
                        if guard.len() > 8192 {
                            let cut = guard.len() - 8192;
                            let boundary = guard
                                .char_indices()
                                .find(|(index, _)| *index >= cut)
                                .map(|(index, _)| index)
                                .unwrap_or(cut);
                            *guard = guard[boundary..].to_string();
                        }
                    }
                    eprintln!("xgrass-harness: {line}");
                }
            });
        }

        let ready = match stdout {
            Some(stdout) => {
                let mut lines = BufReader::new(stdout).lines();
                match tokio::time::timeout(START_TIMEOUT, lines.next_line()).await {
                    Ok(Ok(Some(line))) => {
                        // Drain any stray stdout lines without logging them
                        // (the handshake line is private to this pipe).
                        tokio::spawn(
                            async move { while let Ok(Some(_)) = lines.next_line().await {} },
                        );
                        serde_json::from_str::<ReadyLine>(line.trim())
                            .map_err(|error| format!("sidecar ready 握手无法解析：{error}"))
                    }
                    Ok(Ok(None)) => Err(String::new()),
                    Ok(Err(error)) => Err(format!("读取 sidecar ready 失败：{error}")),
                    Err(_) => Err(format!(
                        "sidecar 启动超时（{} 秒）",
                        START_TIMEOUT.as_secs()
                    )),
                }
            }
            None => Err("sidecar stdout 管道不可用".into()),
        };

        let ready = match ready {
            Ok(ready) => ready,
            Err(parse_error) => {
                let _ = child.start_kill();
                let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                let tail = stderr_tail
                    .lock()
                    .map(|guard| guard.trim().to_string())
                    .unwrap_or_default();
                let info = if tail.contains("already_running") {
                    SidecarInfo::failed(
                        "already_running",
                        "already_running: 数据目录已被另一个 xgrass-harness 实例占用；请手填连接该实例或关闭它".into(),
                    )
                } else {
                    let message = if parse_error.is_empty() {
                        let last = tail.lines().rev().take(3).collect::<Vec<_>>().join(" | ");
                        if last.is_empty() {
                            "sidecar 在发出 ready 前退出".to_string()
                        } else {
                            format!("sidecar 在发出 ready 前退出：{last}")
                        }
                    } else {
                        parse_error
                    };
                    SidecarInfo::failed("failed", message)
                };
                self.publish(info.clone());
                // Never auto-retry an already_running conflict: the existing
                // independent instance must not be taken over.
                if info.status != "already_running" {
                    self.schedule_auto_retry(generation);
                }
                return info;
            }
        };

        if let Err(error) = validate_ready(&ready) {
            let _ = child.start_kill();
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            let info = SidecarInfo::failed("failed", error);
            self.publish(info.clone());
            self.schedule_auto_retry(generation);
            return info;
        }

        let origin = format!("http://127.0.0.1:{}", ready.port);
        if ready.token_kind == "api" {
            if let Err(error) = verify_meta(&origin, &ready.token, &ready.harness_id).await {
                let _ = child.start_kill();
                let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                let info = SidecarInfo::failed("failed", error);
                self.publish(info.clone());
                self.schedule_auto_retry(generation);
                return info;
            }
        }

        let Some(stdin) = child.stdin.take() else {
            let _ = child.start_kill();
            let info = SidecarInfo::failed("failed", "sidecar stdin 管道不可用".into());
            self.publish(info.clone());
            return info;
        };
        let info = SidecarInfo {
            status: "ready".into(),
            origin: origin.clone(),
            port: ready.port,
            token: ready.token.clone(),
            token_kind: ready.token_kind.clone(),
            harness_id: ready.harness_id.clone(),
            protocol_version: ready.protocol_version,
            manage_token: Some(manage_token),
            error: None,
        };
        {
            let mut slot = self.child.lock().await;
            *slot = Some(OwnedChild {
                child,
                stdin,
                generation,
                pid,
            });
        }
        self.publish(info.clone());
        self.spawn_monitor(generation);
        info
    }

    fn schedule_auto_retry(self: &Arc<Self>, failed_generation: u64) {
        if self.shutting_down.load(Ordering::SeqCst) {
            return;
        }
        let attempt = self.attempts.fetch_add(1, Ordering::SeqCst) + 1;
        if attempt > MAX_AUTO_RETRIES {
            let mut current = self.info();
            current.status = "failed".into();
            current.error = Some(format!(
                "sidecar 异常退出并已达到自动重试上限（{MAX_AUTO_RETRIES} 次）：{}",
                current.error.unwrap_or_default()
            ));
            self.publish(current);
            return;
        }
        let manager = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(attempt as u64)).await;
            if manager.shutting_down.load(Ordering::SeqCst) {
                return;
            }
            if manager.generation.load(Ordering::SeqCst) != failed_generation {
                return;
            }
            // Ensure no stale child handle remains before retrying.
            manager.start_internal().await;
        });
    }

    fn spawn_monitor(self: &Arc<Self>, generation: u64) {
        let manager = self.clone();
        let future: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> =
            Box::pin(async move {
                loop {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    if manager.shutting_down.load(Ordering::SeqCst)
                        || manager.generation.load(Ordering::SeqCst) != generation
                    {
                        return;
                    }
                    let exited = {
                        let mut guard = manager.child.lock().await;
                        let Some(owned) = guard.as_mut() else {
                            return;
                        };
                        if owned.generation != generation {
                            return;
                        }
                        match owned.child.try_wait() {
                            Ok(Some(status)) => {
                                let _ = guard.take();
                                Some(status.to_string())
                            }
                            Ok(None) => None,
                            Err(error) => {
                                let _ = guard.take();
                                Some(format!("wait error: {error}"))
                            }
                        }
                    };
                    if let Some(status) = exited {
                        let info = SidecarInfo::failed(
                            "failed",
                            format!("xgrass-harness sidecar 意外退出（{status}）"),
                        );
                        manager.publish(info);
                        manager.schedule_auto_retry(generation);
                        return;
                    }
                }
            });
        tokio::spawn(future);
    }

    /// Stop the owned child gracefully via stdin, then bounded tree kill.
    pub async fn stop_child(&self) {
        let owned = { self.child.lock().await.take() };
        let Some(mut owned) = owned else {
            return;
        };
        let _ = owned.stdin.write_all(b"shutdown\n").await;
        let _ = owned.stdin.flush().await;
        drop(owned.stdin);
        match tokio::time::timeout(Duration::from_secs(5), owned.child.wait()).await {
            Ok(_) => {}
            Err(_) => {
                if let Some(pid) = owned.pid {
                    kill_process_tree(pid);
                }
                let _ = owned.child.start_kill();
                let _ = tokio::time::timeout(Duration::from_secs(2), owned.child.wait()).await;
            }
        }
    }

    /// Called from Tauri's Exit hook. Idempotent.
    pub async fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.stop_child().await;
        let info = SidecarInfo::failed("stopped", String::new());
        let _ = &info;
        if let Ok(mut slot) = self.info.lock() {
            slot.status = "stopped".into();
        }
        self.change.notify_waiters();
    }
}

fn validate_ready(ready: &ReadyLine) -> Result<(), String> {
    if ready.protocol_version != 1 {
        return Err(format!(
            "sidecar 协议版本不兼容：需要 1，实际 {}",
            ready.protocol_version
        ));
    }
    if ready.port == 0 {
        return Err("sidecar ready 缺少实际端口".into());
    }
    if ready.token.trim().is_empty() {
        return Err("sidecar ready 缺少本地凭据".into());
    }
    if ready.harness_id.trim().is_empty() {
        return Err("sidecar ready 缺少 harness_id".into());
    }
    if ready.token_kind != "api" && ready.token_kind != "bootstrap" {
        return Err(format!(
            "sidecar ready token_kind 无效：{}",
            ready.token_kind
        ));
    }
    Ok(())
}

async fn verify_meta(origin: &str, token: &str, expected_harness_id: &str) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| format!("初始化本地 HTTP 客户端失败：{error}"))?;
    let response = client
        .get(format!("{origin}/api/meta"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|error| format!("sidecar meta 校验失败：{error}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "sidecar meta 校验失败：HTTP {}",
            response.status().as_u16()
        ));
    }
    let meta: serde_json::Value = response
        .json()
        .await
        .map_err(|error| format!("sidecar meta 响应无法解析：{error}"))?;
    if meta.get("harness_id").and_then(|v| v.as_str()) != Some(expected_harness_id) {
        return Err("sidecar meta 的 harness_id 与 ready 握手不一致".into());
    }
    if meta.get("protocol_version").and_then(|v| v.as_u64()) != Some(1) {
        return Err("sidecar meta 的 protocol_version 不兼容".into());
    }
    Ok(())
}

/// `tauri dev` rebuilds the harness in the background. Wait so we spawn the
/// freshly linked binary instead of the previous `--reuse-existing` copy.
async fn wait_for_sidecar_rebuild() {
    let lock = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("binaries")
        .join(".sidecar-build.lock");
    if !lock.exists() {
        return;
    }
    eprintln!("xgrass-harness: waiting for sidecar rebuild");
    let deadline = Instant::now() + Duration::from_secs(180);
    while lock.exists() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

fn sidecar_exe_name() -> &'static str {
    if cfg!(windows) {
        "xgrass-harness.exe"
    } else {
        "xgrass-harness"
    }
}

fn target_triple() -> Option<String> {
    if let Ok(value) = std::env::var("TAURI_ENV_TARGET_TRIPLE") {
        if !value.trim().is_empty() {
            return Some(value.trim().to_string());
        }
    }
    if let Ok(value) = std::env::var("CARGO_BUILD_TARGET") {
        if !value.trim().is_empty() {
            return Some(value.trim().to_string());
        }
    }
    // current_exe target directory conventions: target/<triple>/<profile>
    if let Ok(exe) = std::env::current_exe() {
        let parts: Vec<_> = exe.components().collect();
        for window in parts.windows(3) {
            let profile = window[2].as_os_str().to_string_lossy();
            let triple = window[1].as_os_str().to_string_lossy();
            let parent = window[0].as_os_str().to_string_lossy();
            if (profile == "debug" || profile == "release")
                && parent == "target"
                && triple != "debug"
            {
                return Some(triple.to_string());
            }
        }
    }
    None
}

pub fn resolve_sidecar_binary(app: &AppHandle) -> Option<PathBuf> {
    if let Ok(value) = std::env::var("XGRASS_HARNESS_BIN") {
        let path = PathBuf::from(value.trim());
        if !value.trim().is_empty() && path.is_file() {
            return Some(path);
        }
    }
    let exe_name = sidecar_exe_name();
    let triple = target_triple();
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(exe_name));
            candidates.push(dir.join("resources").join(exe_name));
            candidates.push(dir.join("binaries").join(exe_name));
            if let Some(triple) = &triple {
                let ext = if cfg!(windows) { ".exe" } else { "" };
                let name = format!("xgrass-harness-{triple}{ext}");
                candidates.push(dir.join("binaries").join(&name));
                candidates.push(dir.join(&name));
                if let Some(target_dir) = dir.parent() {
                    candidates.push(target_dir.join("binaries").join(&name));
                }
            }
        }
    }
    if let Ok(resource_dir) = app.path().resource_dir() {
        candidates.push(resource_dir.join(exe_name));
        candidates.push(resource_dir.join("binaries").join(exe_name));
        if let Some(triple) = &triple {
            let ext = if cfg!(windows) { ".exe" } else { "" };
            candidates.push(resource_dir.join(format!("xgrass-harness-{triple}{ext}")));
        }
    }
    // Dev fallback relative to the workspace checkout.
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("binaries")
            .join(exe_name),
    );
    if let Some(triple) = &triple {
        let ext = if cfg!(windows) { ".exe" } else { "" };
        candidates.push(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("binaries")
                .join(format!("xgrass-harness-{triple}{ext}")),
        );
    }
    candidates.into_iter().find(|path| path.is_file())
}

fn onnxruntime_dylib_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["onnxruntime.dll"]
    } else if cfg!(target_os = "macos") {
        &["libonnxruntime.dylib", "onnxruntime.dylib"]
    } else {
        &["libonnxruntime.so", "libonnxruntime.so.1"]
    }
}

fn find_onnxruntime_dylib(app: &AppHandle, sidecar: &std::path::Path) -> Option<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(parent) = sidecar.parent() {
        dirs.push(parent.to_path_buf());
        dirs.push(parent.join("onnxruntime"));
    }
    #[cfg(debug_assertions)]
    {
        dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("onnxruntime"));
    }
    if let Some(resource) = resolve_sidecar_resource_dir(app, "onnxruntime") {
        dirs.push(resource);
    }
    if let Ok(resource_dir) = app.path().resource_dir() {
        dirs.push(resource_dir.join("onnxruntime"));
        dirs.push(resource_dir.join("resources").join("onnxruntime"));
    }
    for dir in dirs {
        for name in onnxruntime_dylib_names() {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn apply_onnxruntime_env(app: &AppHandle, sidecar: &std::path::Path, command: &mut Command) {
    if std::env::var_os("ORT_DYLIB_PATH").is_some_and(|value| !value.is_empty()) {
        return;
    }
    if let Some(path) = find_onnxruntime_dylib(app, sidecar) {
        command.env("ORT_DYLIB_PATH", path);
    }
}

fn apply_resource_env(app: &AppHandle, command: &mut Command) {
    for (env_name, dir_name) in [
        ("XGRASS_BUILTIN_APPS", "built-in-apps"),
        ("XGRASS_BUILTIN_SKILLS", "built-in-skills"),
        ("XGRASS_CUA_RUNTIME", "cua-runtime"),
    ] {
        if std::env::var_os(env_name).is_some_and(|value| !value.is_empty()) {
            continue;
        }
        if let Some(path) = resolve_sidecar_resource_dir(app, dir_name) {
            command.env(env_name, path);
        }
    }
}

/// Dev builds read the live workspace trees so a bumped built-in app version
/// seeds `$XGRASS_HOME` on the next sidecar start. Packaged builds use the
/// bundled copy next to the binary.
pub(crate) fn resolve_sidecar_resource_dir(app: &AppHandle, dir_name: &str) -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    {
        let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(dir_name);
        if workspace.is_dir() {
            return Some(workspace);
        }
    }
    let resource_dir = app.path().resource_dir().ok()?;
    for candidate in [
        resource_dir.join(dir_name),
        resource_dir.join("resources").join(dir_name),
    ] {
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(windows)]
fn kill_process_tree(pid: u32) {
    let _ = std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(unix)]
fn kill_process_tree(pid: u32) {
    let _ = std::process::Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status();
}
