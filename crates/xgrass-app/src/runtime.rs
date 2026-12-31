//! Service process runtime: dependency-ordered start, init script marker,
//! `waitFor` probes, process-group / Job Object cleanup and rollback.
//!
//! Every service gets its own process tree. Unix launches it as a process
//! group leader; Windows launches it suspended into a kill-on-close Job Object.
//! Both `process-wrap` wrappers are configured with `KillOnDrop`, so dropping
//! a handle or shutting down the app never leaves orphaned descendants.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use process_wrap::tokio::KillOnDrop;
#[cfg(unix)]
use process_wrap::tokio::ProcessGroup;
use process_wrap::tokio::{ChildWrapper, CommandWrap};
#[cfg(windows)]
use process_wrap::tokio::{CreationFlags, JobObject};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::catalog::{native_path, AppManager, InstalledApp, ManagerInner};
use crate::error::{codes, AppError};
use crate::manifest::{self, ServiceRuntime, ServiceSpec, WaitForKind, WaitForSpec};
use crate::types::{AppKey, AppStatus, AppSummary};

pub(crate) const SCRIPT_TIMEOUT: Duration = Duration::from_secs(60);
const STOP_TIMEOUT: Duration = Duration::from_secs(3);

pub(crate) struct ServiceProcess {
    pub id: String,
    pub child: Box<dyn ChildWrapper>,
    pub log_path: PathBuf,
}

pub(crate) struct RunningApp {
    pub processes: Vec<ServiceProcess>,
    /// Resolved loopback port for every service in this run generation.
    pub service_ports: BTreeMap<String, u16>,
    /// Run generation these processes and credentials belong to.
    pub generation: u64,
}

impl std::fmt::Debug for RunningApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunningApp")
            .field(
                "services",
                &self
                    .processes
                    .iter()
                    .map(|process| process.id.as_str())
                    .collect::<Vec<_>>(),
            )
            .field("ports", &self.service_ports)
            .field("generation", &self.generation)
            .finish()
    }
}

impl AppManager {
    /// Start the app's init script (once) and its services in dependency
    /// order. Idempotent while the app is already running.
    pub async fn start(&self, key: &AppKey) -> Result<AppSummary, AppError> {
        let _guard = crate::catalog::lock_app_lifecycle(&self.inner, key).await;
        start_locked(&self.inner, key).await
    }

    /// Stop every service process tree for one app. Idempotent.
    pub async fn stop(&self, key: &AppKey) -> Result<AppSummary, AppError> {
        let _guard = crate::catalog::lock_app_lifecycle(&self.inner, key).await;
        stop_locked(&self.inner, key).await
    }
}

impl AppManager {
    /// Run generation currently active for one app, if it is running.
    pub fn run_generation(&self, key: &AppKey) -> Option<u64> {
        self.inner.current_generation(key)
    }

    /// Resolved loopback port for one service of a running app.
    pub fn service_port(&self, key: &AppKey, service_id: &str) -> Option<u16> {
        self.inner
            .running
            .lock()
            .expect("running lock")
            .get(key)
            .and_then(|running| running.service_ports.get(service_id).copied())
    }
}

pub(crate) async fn start_locked(
    inner: &Arc<ManagerInner>,
    key: &AppKey,
) -> Result<AppSummary, AppError> {
    let app = {
        let apps = inner.apps.read().expect("apps lock");
        apps.get(key)
            .cloned()
            .ok_or_else(|| AppError::not_found(key))?
    };
    manifest::validate_host_compatibility(&app.manifest)?;
    if app.manifest.host.any() {
        ensure_trusted_host_app(inner, &app)?;
    }
    if inner
        .running
        .lock()
        .expect("running lock")
        .contains_key(key)
    {
        let (status, error) = status_of(inner, key);
        return Ok(app.summary(status, error));
    }
    if inner
        .shutting_down
        .load(std::sync::atomic::Ordering::SeqCst)
    {
        return Err(AppError::new(
            codes::SERVICE_FAILED,
            "app manager is shutting down",
        ));
    }
    // A new run always starts with a fresh generation and no old grants.
    inner.revoke_mcp_tokens(key);
    inner
        .service_generations
        .lock()
        .expect("generation lock")
        .remove(key);
    // Clear a previous failure while this attempt is in flight.
    inner.errors.lock().expect("errors lock").remove(key);
    let generation = inner.next_generation();
    let running = match start_inner(inner, &app, generation).await {
        Ok(running) => running,
        Err(error) => {
            let message = error.message.clone();
            inner
                .errors
                .lock()
                .expect("errors lock")
                .insert(key.clone(), message);
            emit_state(inner, &app, AppStatus::Error, Some(error.message.clone()));
            return Err(error);
        }
    };
    inner
        .service_generations
        .lock()
        .expect("generation lock")
        .insert(key.clone(), generation);
    inner
        .running
        .lock()
        .expect("running lock")
        .insert(key.clone(), running);
    inner.errors.lock().expect("errors lock").remove(key);
    crate::activity::begin_run(inner, key);
    crate::catalog::issue_pty_access(inner, key);
    crate::catalog::issue_host_access(inner, key);
    emit_state(inner, &app, AppStatus::Running, None);
    Ok(app.summary(AppStatus::Running, None))
}

/// Runtime trust check for host-capable apps: host permissions are reserved
/// for bundled built-in apps owned by this host. A manifest with host flags
/// that is not a trusted release built-in must never start, even if it was
/// manually placed in the release root.
fn ensure_trusted_host_app(inner: &Arc<ManagerInner>, app: &InstalledApp) -> Result<(), AppError> {
    if app.channel != crate::types::AppChannel::Release
        || app.task_id.is_some()
        || app.key.task_id().is_some()
    {
        return Err(AppError::new(
            codes::INVALID_MANIFEST,
            format!(
                "app {} declares host capabilities, which only bundled built-in release apps may use",
                app.key
            ),
        ));
    }
    if !app.builtin {
        return Err(AppError::new(
            codes::INVALID_MANIFEST,
            format!(
                "app {} declares host capabilities but is not a trusted built-in app",
                app.key
            ),
        ));
    }
    if !inner.trusted_builtin_ids.contains(&app.manifest.id) {
        return Err(AppError::new(
            codes::INVALID_MANIFEST,
            format!(
                "app {} declares host capabilities but is not in the bundled built-in app list",
                app.key
            ),
        ));
    }
    let config = inner.config.read().expect("app config lock").clone();
    let release_root = std::fs::canonicalize(&config.release_root).map_err(|error| {
        AppError::io(
            format!("resolve release root {}", config.release_root.display()),
            error,
        )
    })?;
    let root_dir = std::fs::canonicalize(&app.root_dir)
        .map_err(|error| AppError::io("resolve app root", error))?;
    if !root_dir.starts_with(&release_root) || root_dir == release_root {
        return Err(AppError::new(
            codes::PATH_ESCAPE,
            format!("app {} root is outside the release root", app.key),
        ));
    }
    let Some(dir_name) = root_dir.file_name().and_then(|name| name.to_str()) else {
        return Err(AppError::new(
            codes::INVALID_MANIFEST,
            format!("app {} root has no valid id directory", app.key),
        ));
    };
    if dir_name != app.manifest.id {
        return Err(AppError::new(
            codes::INVALID_MANIFEST,
            format!(
                "app {} directory {dir_name:?} does not match manifest id",
                app.key
            ),
        ));
    }
    if !crate::catalog::builtin_marker_valid(&root_dir, &app.manifest.id) {
        return Err(AppError::new(
            codes::INVALID_MANIFEST,
            format!(
                "app {} lacks a valid built-in marker for host capabilities",
                app.key
            ),
        ));
    }
    // Every host MCP server must match a declared capability kind.
    for server in &app.manifest.mcp {
        if server.command.trim() == "host" {
            let Some(kind) = crate::host::HostKind::from_mcp_name(&server.name) else {
                return Err(AppError::invalid_manifest(format!(
                    "app {} host MCP server {:?} is not a host capability kind",
                    app.key, server.name
                )));
            };
            if !app.manifest.host.allows(kind) {
                return Err(AppError::invalid_manifest(format!(
                    "app {} host MCP server {:?} is not declared",
                    app.key, server.name
                )));
            }
        }
    }
    Ok(())
}

async fn start_inner(
    inner: &Arc<ManagerInner>,
    app: &InstalledApp,
    generation: u64,
) -> Result<RunningApp, AppError> {
    // Data directory must stay inside the app root and not be a symlink escape.
    ensure_data_dir(app)?;
    let gateway_port = *inner.gateway_port.read().expect("gateway port lock");

    // Init runs once; a successful run writes the marker atomically.
    if let Some(init) = app.manifest.scripts.init.as_deref() {
        let marker = app.data_dir.join(".initialized");
        if !marker.exists() {
            run_script(inner, app, "init", init, gateway_port, SCRIPT_TIMEOUT).await?;
            write_marker(&marker)?;
        }
    }

    // Reserve/check configured ports before spawning anything.
    for service in &app.manifest.services {
        if let Some(port) = service.port {
            check_port_available(port, &service.id)?;
        }
    }

    let order = manifest::service_order(&app.manifest.services)?;
    let mut running = RunningApp {
        processes: Vec::new(),
        service_ports: BTreeMap::new(),
        generation,
    };
    for index in order {
        let service = &app.manifest.services[index];
        if let Err(error) = spawn_and_wait(inner, app, service, gateway_port, &mut running).await {
            rollback(&mut running).await;
            return Err(error);
        }
    }
    Ok(running)
}

fn ensure_data_dir(app: &InstalledApp) -> Result<(), AppError> {
    let root = std::fs::canonicalize(&app.root_dir).map_err(|error| {
        AppError::io(
            format!("resolve install root {}", app.root_dir.display()),
            error,
        )
    })?;
    match std::fs::symlink_metadata(&app.data_dir) {
        Ok(meta) => {
            if !meta.file_type().is_dir() {
                return Err(AppError::new(
                    codes::PATH_ESCAPE,
                    format!(
                        "data path {} is not a real directory",
                        app.data_dir.display()
                    ),
                ));
            }
            let data = std::fs::canonicalize(&app.data_dir).map_err(|error| {
                AppError::io(
                    format!("resolve data dir {}", app.data_dir.display()),
                    error,
                )
            })?;
            if !data.starts_with(&root) || data == root {
                return Err(AppError::new(
                    codes::PATH_ESCAPE,
                    "app data directory escapes the install root",
                ));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir_all(&app.data_dir)
                .map_err(|error| AppError::io("create app data directory", error))?;
        }
        Err(error) => {
            return Err(AppError::io("inspect app data directory", error));
        }
    }
    let logs = app.data_dir.join("logs");
    std::fs::create_dir_all(&logs)
        .map_err(|error| AppError::io("create app log directory", error))?;
    Ok(())
}

fn write_marker(marker: &Path) -> Result<(), AppError> {
    let temp = marker.with_file_name(format!(
        ".initialized.tmp-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::write(&temp, b"ok\n").map_err(|error| AppError::io("write init marker", error))?;
    match std::fs::rename(&temp, marker) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&temp);
            Err(AppError::io("commit init marker", error))
        }
    }
}

fn check_port_available(port: u16, service_id: &str) -> Result<(), AppError> {
    match std::net::TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => {
            drop(listener);
            Ok(())
        }
        Err(error) => Err(AppError::new(
            codes::PORT_CONFLICT,
            format!("service {service_id:?} cannot bind port {port}: {error}"),
        )),
    }
}

fn allocate_loopback_port(service_id: &str) -> Result<u16, AppError> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|error| {
        AppError::new(
            codes::PORT_CONFLICT,
            format!("service {service_id:?} cannot allocate a loopback port: {error}"),
        )
    })?;
    let port = listener
        .local_addr()
        .map_err(|error| {
            AppError::new(
                codes::PORT_CONFLICT,
                format!("service {service_id:?} loopback address: {error}"),
            )
        })?
        .port();
    drop(listener);
    Ok(port)
}

async fn spawn_and_wait(
    inner: &Arc<ManagerInner>,
    app: &InstalledApp,
    service: &ServiceSpec,
    gateway_port: Option<u16>,
    running: &mut RunningApp,
) -> Result<(), AppError> {
    let port = match service.port {
        Some(port) => port,
        None => allocate_loopback_port(&service.id)?,
    };
    let process = spawn_service(inner, app, service, port, gateway_port)?;
    let log_path = process.log_path.clone();
    running.processes.push(process);
    running.service_ports.insert(service.id.clone(), port);
    let wait = service.wait_for.clone();
    if let Some(wait) = wait {
        wait_ready(app, service, port, &wait, &log_path, running).await?;
    }
    Ok(())
}

async fn wait_ready(
    app: &InstalledApp,
    service: &ServiceSpec,
    port: u16,
    wait: &WaitForSpec,
    log_path: &Path,
    running: &mut RunningApp,
) -> Result<(), AppError> {
    let Some(process) = running.processes.last_mut() else {
        return Ok(());
    };
    let deadline = Instant::now() + Duration::from_millis(wait.timeout_ms);
    loop {
        match process.child.try_wait() {
            Ok(Some(status)) => {
                let tail = sanitize_output(&log_tail(log_path), app);
                return Err(AppError::new(
                    codes::SERVICE_FAILED,
                    format!(
                        "service {:?} exited with {status} before becoming ready{tail}",
                        service.id
                    ),
                ));
            }
            Ok(None) => {}
            Err(error) => {
                return Err(AppError::new(
                    codes::SERVICE_FAILED,
                    format!("service {:?} wait failed: {error}", service.id),
                ));
            }
        }
        let ready = match wait.kind {
            WaitForKind::Tcp => tcp_ready(port).await,
            WaitForKind::Http => {
                let path = wait.path.as_deref().unwrap_or("/");
                http_ready(port, path).await
            }
        };
        if ready {
            return Ok(());
        }
        if Instant::now() >= deadline {
            let tail = sanitize_output(&log_tail(log_path), app);
            return Err(AppError::new(
                codes::WAIT_TIMEOUT,
                format!(
                    "service {:?} was not ready on port {port} within {} ms{tail}",
                    service.id, wait.timeout_ms
                ),
            ));
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

async fn tcp_ready(port: u16) -> bool {
    matches!(
        tokio::time::timeout(
            Duration::from_millis(250),
            TcpStream::connect(("127.0.0.1", port))
        )
        .await,
        Ok(Ok(_))
    )
}

async fn http_ready(port: u16, path: &str) -> bool {
    let request =
        format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    let probe = async move {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.ok()?;
        stream.write_all(request.as_bytes()).await.ok()?;
        let mut buffer = [0u8; 512];
        let read = stream.read(&mut buffer).await.ok()?;
        if read == 0 {
            return None;
        }
        let text = String::from_utf8_lossy(&buffer[..read]);
        let status_line = text.lines().next()?;
        let mut parts = status_line.split_whitespace();
        let version = parts.next()?;
        let status: u16 = parts.next()?.parse().ok()?;
        if version.starts_with("HTTP/") && (200..400).contains(&status) {
            Some(())
        } else {
            None
        }
    };
    matches!(
        tokio::time::timeout(Duration::from_millis(500), probe).await,
        Ok(Some(()))
    )
}

fn spawn_service(
    inner: &Arc<ManagerInner>,
    app: &InstalledApp,
    service: &ServiceSpec,
    port: u16,
    gateway_port: Option<u16>,
) -> Result<ServiceProcess, AppError> {
    let log_path = app
        .data_dir
        .join("logs")
        .join(format!("{}.log", service.id));
    let (candidates, args) = service_command(inner, app, service)?;
    let env = app.process_env_for_service(gateway_port, &service.id, port);
    let mut last_error = None;
    for program in candidates {
        match spawn_wrapped(&program, &args, app, &env, &log_path) {
            Ok(child) => {
                return Ok(ServiceProcess {
                    id: service.id.clone(),
                    child,
                    log_path,
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                last_error = Some(error);
                continue;
            }
            Err(error) => {
                return Err(AppError::new(
                    codes::SERVICE_FAILED,
                    format!("failed to spawn service {:?}: {error}", service.id),
                ));
            }
        }
    }
    Err(AppError::new(
        codes::SERVICE_FAILED,
        format!(
            "service {:?} executable not found ({}): {}",
            service.id,
            candidates_display(service),
            last_error
                .map(|error| error.to_string())
                .unwrap_or_else(|| "no candidate".into())
        ),
    ))
}

fn candidates_display(service: &ServiceSpec) -> String {
    match service.runtime {
        ServiceRuntime::Python => "python".into(),
        ServiceRuntime::Node => "node".into(),
        ServiceRuntime::Command => service.script.clone(),
    }
}

fn spawn_wrapped(
    program: &PathBuf,
    args: &[String],
    app: &InstalledApp,
    env: &BTreeMap<String, String>,
    log_path: &Path,
) -> std::io::Result<Box<dyn ChildWrapper>> {
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)?;
    let log_err = log.try_clone()?;
    let mut wrap = CommandWrap::with_new(native_path(program), |command| {
        command
            .args(args)
            .current_dir(native_path(&app.app_dir))
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log_err));
        for (name, value) in env {
            command.env(name, value);
        }
    });
    #[cfg(unix)]
    {
        wrap.wrap(ProcessGroup::leader());
        wrap.wrap(KillOnDrop);
    }
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;
        wrap.wrap(CreationFlags(CREATE_NO_WINDOW));
        wrap.wrap(JobObject);
        wrap.wrap(KillOnDrop);
    }
    wrap.spawn()
}

/// Resolve executable candidates and full arguments for one service.
fn service_command(
    inner: &ManagerInner,
    app: &InstalledApp,
    service: &ServiceSpec,
) -> Result<(Vec<PathBuf>, Vec<String>), AppError> {
    match service.runtime {
        ServiceRuntime::Python => {
            let script = manifest::resolve_inside(&app.app_dir, &service.script, "service.script")?;
            let candidates = python_candidates(inner);
            let mut args = vec![native_path(&script).to_string_lossy().into_owned()];
            args.extend(service.args.iter().cloned());
            Ok((candidates, args))
        }
        ServiceRuntime::Node => {
            let script = manifest::resolve_inside(&app.app_dir, &service.script, "service.script")?;
            let candidates = node_candidates(inner);
            let mut args = vec![native_path(&script).to_string_lossy().into_owned()];
            args.extend(service.args.iter().cloned());
            Ok((candidates, args))
        }
        ServiceRuntime::Command => {
            let raw = service.script.trim();
            let looks_like_path = raw.contains('/') || raw.contains('\\') || raw.starts_with('.');
            if looks_like_path {
                let program = manifest::resolve_inside(&app.app_dir, raw, "service.script")?;
                Ok((vec![native_path(&program)], service.args.clone()))
            } else if raw.is_empty() {
                Err(AppError::new(
                    codes::SERVICE_FAILED,
                    format!("service {:?} has an empty command", service.id),
                ))
            } else {
                Ok((vec![PathBuf::from(raw)], service.args.clone()))
            }
        }
    }
}

fn python_candidates(inner: &ManagerInner) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(config) = inner.config.read() {
        push_unique(&mut candidates, config.python.clone());
    }
    if let Some(value) = std::env::var_os("XGRASS_PYTHON") {
        if !value.is_empty() {
            push_unique(&mut candidates, Some(PathBuf::from(value)));
        }
    }
    if cfg!(windows) {
        push_unique(&mut candidates, Some(PathBuf::from("python")));
        push_unique(&mut candidates, Some(PathBuf::from("python3")));
    } else {
        push_unique(&mut candidates, Some(PathBuf::from("python3")));
        push_unique(&mut candidates, Some(PathBuf::from("python")));
    }
    candidates
}

fn node_candidates(inner: &ManagerInner) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(config) = inner.config.read() {
        push_unique(&mut candidates, config.node.clone());
    }
    if let Some(value) = std::env::var_os("XGRASS_NODE") {
        if !value.is_empty() {
            push_unique(&mut candidates, Some(PathBuf::from(value)));
        }
    }
    push_unique(&mut candidates, Some(PathBuf::from("node")));
    candidates
}

fn push_unique(candidates: &mut Vec<PathBuf>, path: Option<PathBuf>) {
    let Some(path) = path.filter(|path| !path.as_os_str().is_empty()) else {
        return;
    };
    if candidates.iter().any(|existing| existing == &path) {
        return;
    }
    candidates.push(path);
}

async fn rollback(running: &mut RunningApp) {
    while let Some(mut process) = running.processes.pop() {
        kill_process(&mut process).await;
    }
}

async fn kill_process(process: &mut ServiceProcess) {
    let _ = process.child.start_kill();
    let _ = tokio::time::timeout(STOP_TIMEOUT, process.child.wait()).await;
}

pub(crate) async fn stop_locked(
    inner: &Arc<ManagerInner>,
    key: &AppKey,
) -> Result<AppSummary, AppError> {
    let app = {
        let apps = inner.apps.read().expect("apps lock");
        apps.get(key).cloned()
    };
    let running = inner.running.lock().expect("running lock").remove(key);
    inner.revoke_mcp_tokens(key);
    inner
        .service_generations
        .lock()
        .expect("generation lock")
        .remove(key);
    if let Some(mut running) = running {
        while let Some(mut process) = running.processes.pop() {
            kill_process(&mut process).await;
        }
    }
    // Closing an app ends every user and worker PTY session under its key and
    // drops its activity stream/subscribers so old calls cannot leak into a
    // later run generation.
    if let Some(host) = inner.pty.read().expect("pty host lock").clone() {
        host.close_app(&key.as_string());
    }
    if let Some(host) = inner
        .browser_host
        .read()
        .expect("browser host lock")
        .clone()
    {
        host.close_app(&key.as_string());
    }
    crate::activity::end_run(inner, key);
    crate::catalog::revoke_pty_access(inner, key);
    crate::catalog::revoke_host_access(inner, key);
    crate::catalog::clear_focus(inner, key);
    inner.errors.lock().expect("errors lock").remove(key);
    let Some(app) = app else {
        return Err(AppError::not_found(key));
    };
    emit_state(inner, &app, AppStatus::Stopped, None);
    Ok(app.summary(AppStatus::Stopped, None))
}

pub(crate) async fn stop_all_locked(inner: &Arc<ManagerInner>) {
    let entries: Vec<(AppKey, RunningApp)> = {
        let mut running = inner.running.lock().expect("running lock");
        running.drain().collect()
    };
    inner.mcp_tokens.lock().expect("mcp tokens lock").clear();
    inner
        .service_generations
        .lock()
        .expect("generation lock")
        .clear();
    let pty_host = inner.pty.read().expect("pty host lock").clone();
    let browser_host = inner
        .browser_host
        .read()
        .expect("browser host lock")
        .clone();
    for (key, mut running) in entries {
        while let Some(mut process) = running.processes.pop() {
            kill_process(&mut process).await;
        }
        if let Some(host) = &pty_host {
            host.close_app(&key.as_string());
        }
        if let Some(host) = &browser_host {
            host.close_app(&key.as_string());
        }
        crate::activity::end_run(inner, &key);
        crate::catalog::revoke_pty_access(inner, &key);
        crate::catalog::revoke_host_access(inner, &key);
        crate::catalog::clear_focus(inner, &key);
    }
    crate::activity::clear_all(inner);
    crate::catalog::clear_pty_access(inner);
    crate::catalog::clear_all_host_state(inner);
    if let Some(host) = browser_host {
        host.shutdown();
    }
    inner.errors.lock().expect("errors lock").clear();
}

fn status_of(inner: &Arc<ManagerInner>, key: &AppKey) -> (AppStatus, Option<String>) {
    if inner
        .running
        .lock()
        .expect("running lock")
        .contains_key(key)
    {
        return (AppStatus::Running, None);
    }
    if let Some(error) = inner.errors.lock().expect("errors lock").get(key).cloned() {
        return (AppStatus::Error, Some(error));
    }
    (AppStatus::Stopped, None)
}

fn emit_state(
    inner: &Arc<ManagerInner>,
    app: &InstalledApp,
    status: AppStatus,
    error: Option<String>,
) {
    let summary = app.summary(status, error);
    let _ = inner
        .events
        .send(crate::types::AppEvent::StateChanged(summary));
}

/// Run a manifest `scripts.install` / `scripts.init` file with a timeout.
pub(crate) async fn run_script(
    inner: &Arc<ManagerInner>,
    app: &InstalledApp,
    label: &str,
    relative: &str,
    gateway_port: Option<u16>,
    timeout: Duration,
) -> Result<(), AppError> {
    let script = manifest::resolve_inside(&app.app_dir, relative, "scripts")?;
    let script = native_path(&script);
    if !script.is_file() {
        return Err(AppError::new(
            codes::SERVICE_FAILED,
            format!("{label} script {relative:?} is not a file"),
        ));
    }
    let extension = script
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let script_arg = script.to_string_lossy().into_owned();
    let (program, args): (PathBuf, Vec<String>) = match extension.as_str() {
        "py" => (
            python_candidates(inner)
                .into_iter()
                .next()
                .unwrap_or_else(|| PathBuf::from("python")),
            vec![script_arg],
        ),
        "js" | "mjs" | "cjs" => (
            node_candidates(inner)
                .into_iter()
                .next()
                .unwrap_or_else(|| PathBuf::from("node")),
            vec![script_arg],
        ),
        "sh" | "bash" => (PathBuf::from("sh"), vec![script_arg]),
        "ps1" => (
            PathBuf::from("powershell"),
            vec![
                "-NoProfile".into(),
                "-ExecutionPolicy".into(),
                "Bypass".into(),
                "-File".into(),
                script_arg,
            ],
        ),
        "bat" | "cmd" => (PathBuf::from("cmd"), vec!["/C".into(), script_arg]),
        _ => (PathBuf::from(script_arg), Vec::new()),
    };
    let env = app.process_env(gateway_port);
    let app_dir = native_path(&app.app_dir);
    let mut wrap = CommandWrap::with_new(native_path(&program), |command| {
        command
            .args(&args)
            .current_dir(&app_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (name, value) in &env {
            command.env(name, value);
        }
    });
    #[cfg(unix)]
    {
        wrap.wrap(ProcessGroup::leader());
        wrap.wrap(KillOnDrop);
    }
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;
        wrap.wrap(CreationFlags(CREATE_NO_WINDOW));
        wrap.wrap(JobObject);
        wrap.wrap(KillOnDrop);
    }
    let child = wrap.spawn().map_err(|error| {
        AppError::new(
            codes::SERVICE_FAILED,
            format!("failed to start {label} script {relative:?}: {error}"),
        )
    })?;
    let mut wait = Box::into_pin(child.wait_with_output());
    let output = match tokio::time::timeout(timeout, &mut wait).await {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => {
            return Err(AppError::new(
                codes::SERVICE_FAILED,
                format!("{label} script {relative:?} failed: {error}"),
            ));
        }
        Err(_) => {
            // Dropping the wait future (and pinned child) triggers KillOnDrop /
            // Job Object cleanup for the whole script process tree.
            drop(wait);
            return Err(AppError::new(
                codes::WAIT_TIMEOUT,
                format!(
                    "{label} script {relative:?} timed out after {} ms",
                    timeout.as_millis()
                ),
            ));
        }
    };
    if !output.status.success() {
        let stderr = sanitize_output(&String::from_utf8_lossy(&output.stderr), app);
        let stdout = sanitize_output(&String::from_utf8_lossy(&output.stdout), app);
        let detail = [stderr.trim(), stdout.trim()]
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        return Err(AppError::new(
            codes::SERVICE_FAILED,
            format!(
                "{label} script {relative:?} exited with {}{}",
                output.status,
                if detail.is_empty() {
                    String::new()
                } else {
                    format!(": {detail}")
                }
            ),
        ));
    }
    Ok(())
}

fn log_tail(path: &Path) -> String {
    const MAX: usize = 2048;
    let Ok(bytes) = std::fs::read(path) else {
        return String::new();
    };
    let start = bytes.len().saturating_sub(MAX);
    let tail = String::from_utf8_lossy(&bytes[start..]).trim().to_string();
    if tail.is_empty() {
        String::new()
    } else {
        format!("\nlog tail:\n{tail}")
    }
}

pub(crate) fn sanitize_output(text: &str, app: &InstalledApp) -> String {
    let mut output = text.to_string();
    for token in [&app.tokens.service, &app.tokens.mcp, &app.tokens.message] {
        if !token.is_empty() {
            output = output.replace(token, "[redacted]");
        }
    }
    output
}

/// Expose a stable snapshot helper used by tests.
#[allow(dead_code)]
pub(crate) fn debug_running_services(inner: &Arc<ManagerInner>, key: &AppKey) -> Vec<String> {
    inner
        .running
        .lock()
        .expect("running lock")
        .get(key)
        .map(|running| {
            running
                .processes
                .iter()
                .map(|process| format!("{}:{}", process.id, process.child.id().unwrap_or(0)))
                .collect()
        })
        .unwrap_or_default()
}

#[allow(dead_code)]
pub(crate) fn running_json(inner: &Arc<ManagerInner>, key: &AppKey) -> serde_json::Value {
    json!({
        "running": inner.running.lock().expect("running lock").contains_key(key),
        "errors": inner.errors.lock().expect("errors lock").get(key).cloned(),
    })
}
