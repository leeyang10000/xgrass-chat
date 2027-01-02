//! Packaging: atomic directory install, zip import/export, uninstall and the
//! dev scaffold used by worker tools.

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use serde_json::{json, Value};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::catalog::{scan_into, AppManager, AppTokens, InstalledApp, ManagerInner};
use crate::error::{codes, AppError};
use crate::manifest;
use crate::runtime::{self, SCRIPT_TIMEOUT};
use crate::types::{AppChannel, AppExportResult, AppKey, AppStatus, AppSummary, TaskContext};

const MAX_ZIP_ENTRIES: usize = 2048;
const MAX_ZIP_ENTRY_BYTES: u64 = 32 * 1024 * 1024;
const MAX_ZIP_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

/// Removes a temporary directory on drop (used by zip import and staging).
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

impl AppManager {
    /// Install one app directory (`source/app/app.json`) into the channel's
    /// root, refusing an existing app. Staging + atomic rename means a partial
    /// copy is never visible.
    pub async fn install(
        &self,
        source: &Path,
        channel: AppChannel,
        task_context: Option<TaskContext>,
    ) -> Result<AppSummary, AppError> {
        self.install_with_options(source, channel, task_context, false)
            .await
    }

    /// Install with an explicit `replace` switch. Replacing first stops the
    /// old process tree and preserves its `data/` directory.
    pub async fn install_with_options(
        &self,
        source: &Path,
        channel: AppChannel,
        task_context: Option<TaskContext>,
        replace: bool,
    ) -> Result<AppSummary, AppError> {
        install_locked(&self.inner, source, channel, task_context, replace).await
    }

    /// Scaffold a minimal dev static app under
    /// `<workdir>/tasks/{task_id}/apps/{id}`. Never writes the release root.
    pub fn scaffold_dev(&self, task_id: i64, id: &str) -> Result<AppSummary, AppError> {
        manifest::validate_id(id)?;
        if task_id <= 0 {
            return Err(AppError::new(
                codes::INVALID_ARGUMENTS,
                "task id must be positive",
            ));
        }
        let workdir = self.workdir();
        let workdir_canon = std::fs::canonicalize(&workdir)
            .map_err(|error| AppError::io("resolve workdir", error))?;
        let apps_root = workdir_canon
            .join("tasks")
            .join(task_id.to_string())
            .join("apps");
        let target = apps_root.join(id);
        if std::fs::symlink_metadata(&target).is_ok() {
            return Err(AppError::new(
                codes::ALREADY_EXISTS,
                format!("app {id:?} already exists in this task; choose another id"),
            ));
        }
        ensure_existing_ancestor_inside(&workdir_canon, &target)?;
        std::fs::create_dir_all(&target)
            .map_err(|error| AppError::io("create scaffold directory", error))?;
        let target_canon = std::fs::canonicalize(&target)
            .map_err(|error| AppError::io("resolve scaffold directory", error))?;
        if !target_canon.starts_with(&workdir_canon) {
            let _ = std::fs::remove_dir_all(&target);
            return Err(AppError::new(
                codes::PATH_ESCAPE,
                "scaffold directory escapes the workdir",
            ));
        }
        let build = || -> Result<(), AppError> {
            let app_dir = target.join("app");
            let ui_dir = app_dir.join("ui");
            std::fs::create_dir_all(&ui_dir)
                .map_err(|error| AppError::io("create app/ui", error))?;
            let manifest = json!({
                "id": id,
                "name": id,
                "version": "0.1.0",
                "description": "Dev app scaffolded by a worker",
                "i18n": {
                    "zh": {
                        "name": id,
                        "description": "任务工作区里脚手架生成的开发应用"
                    }
                },
                "channel": "dev",
                "category": "other",
                "ui": { "type": "static", "entry": "ui/index.html" }
            });
            let manifest_text = serde_json::to_string_pretty(&manifest)
                .map_err(|error| AppError::invalid_manifest(error.to_string()))?;
            std::fs::write(app_dir.join("app.json"), manifest_text)
                .map_err(|error| AppError::io("write app.json", error))?;
            std::fs::write(
                ui_dir.join("index.html"),
                SCAFFOLD_INDEX_HTML.replace("{{APP_ID}}", id),
            )
            .map_err(|error| AppError::io("write ui/index.html", error))?;
            std::fs::write(app_dir.join("README.md"), scaffold_readme(id))
                .map_err(|error| AppError::io("write README.md", error))?;
            std::fs::create_dir_all(target.join("data"))
                .map_err(|error| AppError::io("create app data", error))?;
            Ok(())
        };
        if let Err(error) = build() {
            let _ = std::fs::remove_dir_all(&target);
            return Err(error);
        }
        if let Err(error) = init_dev_git_repo(&self.inner, &target) {
            let _ = std::fs::remove_dir_all(&target);
            return Err(error);
        }
        let key = AppKey::dev(task_id, id);
        // Rescan so the new app is immediately visible with DEV badge.
        scan_into(&self.inner)?;
        self.emit(crate::types::AppEvent::CatalogChanged);
        let app = self.app(&key)?;
        let summary = app.summary(AppStatus::Stopped, None);
        self.emit(crate::types::AppEvent::StateChanged(summary.clone()));
        Ok(summary)
    }

    /// Export one app's `app/` tree as a zip written to `destination`.
    /// Refuses to write inside the app's own `app/` or `data/` directory and
    /// never includes `data/`.
    pub fn export(&self, key: &AppKey, destination: &Path) -> Result<AppExportResult, AppError> {
        let app = self.app(key)?;
        if app.builtin {
            return Err(AppError::new(
                codes::BUILTIN_APP,
                format!("app {key} is built in and cannot be exported"),
            ));
        }
        let file_name = export_file_name(&app);
        let destination = absolute_path(destination)?;
        let Some(parent) = destination.parent() else {
            return Err(AppError::new(
                codes::INVALID_ARGUMENTS,
                "export destination needs a parent directory",
            ));
        };
        if destination.file_name().is_none() {
            return Err(AppError::new(
                codes::INVALID_ARGUMENTS,
                "export destination needs a file name",
            ));
        }
        let parent_canon = std::fs::canonicalize(parent).map_err(|error| {
            AppError::new(
                codes::INVALID_ARGUMENTS,
                format!(
                    "export destination directory {} does not exist: {error}",
                    parent.display()
                ),
            )
        })?;
        if path_inside(&parent_canon, &app.root_dir) {
            return Err(AppError::new(
                codes::PATH_ESCAPE,
                "refusing to export the app zip inside the app's own install directory",
            ));
        }
        let destination = parent_canon.join(destination.file_name().unwrap_or_default());
        if let Ok(existing) = std::fs::canonicalize(&destination) {
            if path_inside(&existing, &app.root_dir) {
                return Err(AppError::new(
                    codes::PATH_ESCAPE,
                    "refusing to export the app zip inside the app's own install directory",
                ));
            }
        }
        let bytes = export_app_bytes(&app)?;
        let temp = parent_canon.join(format!(
            ".{}.tmp-{}",
            destination
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("app"),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::write(&temp, &bytes)
            .map_err(|error| AppError::io(format!("write {}", temp.display()), error))?;
        if let Err(error) = remove_file_if_exists(&destination) {
            let _ = std::fs::remove_file(&temp);
            return Err(error);
        }
        if let Err(error) = std::fs::rename(&temp, &destination) {
            let _ = std::fs::remove_file(&temp);
            return Err(AppError::io("commit exported zip", error));
        }
        Ok(AppExportResult {
            key: key.as_string(),
            file_name,
            destination: crate::catalog::native_path(&destination)
                .to_string_lossy()
                .into_owned(),
        })
    }

    /// Export to bytes for browser downloads and tests.
    pub fn export_bytes(&self, key: &AppKey) -> Result<(String, Vec<u8>), AppError> {
        let app = self.app(key)?;
        if app.builtin {
            return Err(AppError::new(
                codes::BUILTIN_APP,
                format!("app {key} is built in and cannot be exported"),
            ));
        }
        let bytes = export_app_bytes(&app)?;
        Ok((export_file_name(&app), bytes))
    }

    /// Alias for [`AppManager::import_zip`] matching the plan vocabulary.
    pub async fn import(&self, bytes: &[u8], task_id: Option<i64>) -> Result<AppSummary, AppError> {
        self.import_zip(bytes, task_id).await
    }

    /// Alias for [`AppManager::import_zip`].
    pub async fn install_zip(
        &self,
        bytes: &[u8],
        task_id: Option<i64>,
    ) -> Result<AppSummary, AppError> {
        self.import_zip(bytes, task_id).await
    }

    /// Alias for [`AppManager::scaffold_dev`].
    pub fn scaffold(&self, task_id: i64, id: &str) -> Result<AppSummary, AppError> {
        self.scaffold_dev(task_id, id)
    }

    /// Import a zip package. The manifest's explicit `channel` decides the
    /// target; archive paths never do. Dev imports need a task id, otherwise
    /// `task_required` tells the caller to pick one and retry.
    pub async fn import_zip(
        &self,
        bytes: &[u8],
        task_id: Option<i64>,
    ) -> Result<AppSummary, AppError> {
        let temp = TempDir::new(std::env::temp_dir().join(format!(
            "xgrass-app-import-{}",
            uuid::Uuid::new_v4().simple()
        )));
        std::fs::create_dir_all(&temp.path)
            .map_err(|error| AppError::io("create import directory", error))?;
        extract_zip(bytes, &temp.path)?;
        let manifest_path = temp.path.join("app").join("app.json");
        let parsed = manifest::read_manifest_file(&manifest_path, None)?;
        let channel = parsed.channel;
        let context = match channel {
            AppChannel::Release => None,
            AppChannel::Dev => {
                let Some(task_id) = task_id.filter(|id| *id > 0) else {
                    return Err(AppError::new(
                        codes::TASK_REQUIRED,
                        "this is a dev app; choose a task to import it into",
                    ));
                };
                Some(TaskContext::new(task_id))
            }
        };
        let summary = self.install(&temp.path, channel, context).await?;
        drop(temp);
        Ok(summary)
    }

    /// Uninstall one app. Always stops its process tree first. By default only
    /// `app/` is removed and `data/` survives; `purge_data = true` removes the
    /// whole install root (irreversible; callers must ask explicitly).
    /// Built-in apps are protected and always rejected.
    pub async fn uninstall(&self, key: &AppKey, purge_data: bool) -> Result<AppSummary, AppError> {
        let _guard = crate::catalog::lock_app_lifecycle(&self.inner, key).await;
        let app = self.app(key)?;
        if app.builtin {
            return Err(AppError::new(
                codes::BUILTIN_APP,
                format!("app {key} is built in and cannot be uninstalled"),
            ));
        }
        // First stop every service/process (emits stopped state).
        let _ = runtime::stop_locked(&self.inner, key).await;
        verify_app_roots(&self.inner, &app)?;
        let app_dir = std::fs::canonicalize(&app.app_dir).map_err(|error| {
            AppError::io(format!("resolve app dir {}", app.app_dir.display()), error)
        })?;
        if purge_data {
            remove_directory_checked(&app.root_dir, &app.root_dir)?;
        } else {
            remove_directory_checked(&app_dir, &app.root_dir)?;
        }
        self.inner.apps.write().expect("apps lock").remove(key);
        self.inner.errors.lock().expect("errors lock").remove(key);
        let summary = app.summary(AppStatus::Uninstalled, None);
        self.emit(crate::types::AppEvent::StateChanged(summary.clone()));
        self.emit(crate::types::AppEvent::CatalogChanged);
        Ok(summary)
    }
}

async fn install_locked(
    inner: &Arc<ManagerInner>,
    source: &Path,
    channel: AppChannel,
    task_context: Option<TaskContext>,
    replace: bool,
) -> Result<AppSummary, AppError> {
    let source = absolute_path(source)?;
    let source_canon = std::fs::canonicalize(&source).map_err(|error| {
        AppError::new(
            codes::INVALID_ARGUMENTS,
            format!("app source {} is not accessible: {error}", source.display()),
        )
    })?;
    let source_app = std::fs::canonicalize(source_canon.join("app")).map_err(|error| {
        AppError::new(
            codes::INVALID_ARGUMENTS,
            format!(
                "app source {} must contain app/app.json: {error}",
                source_canon.display()
            ),
        )
    })?;
    if !source_app.starts_with(&source_canon) {
        return Err(AppError::new(
            codes::PATH_ESCAPE,
            "app source escapes its directory",
        ));
    }
    let parsed = manifest::read_manifest_file(&source_app.join("app.json"), Some(channel))?;
    let manifest = parsed.manifest;
    manifest::validate_host_compatibility(&manifest)?;
    if manifest.host.any()
        || manifest
            .mcp
            .iter()
            .any(|server| server.command.trim() == "host")
    {
        return Err(AppError::new(
            codes::INVALID_MANIFEST,
            "host.pty, host.browser, host.library, host.tasks, host.knowledge, host.schedule, host.tts and command \"host\" are reserved for built-in apps",
        ));
    }
    let id = manifest.id.clone();
    let key = compute_key(inner, channel, task_context, &id)?;
    let _guard = crate::catalog::lock_app_lifecycle(inner, &key).await;
    let config = inner.config.read().expect("app config lock").clone();
    let target_root = target_root_for(&config, channel, task_context, &id)?;
    let parent = target_root
        .parent()
        .ok_or_else(|| AppError::new(codes::INVALID_ARGUMENTS, "invalid install target"))?
        .to_path_buf();
    let channel_root = match channel {
        AppChannel::Release => config.release_root.clone(),
        AppChannel::Dev => config.workdir.clone(),
    };
    let channel_root = std::fs::canonicalize(&channel_root)
        .map_err(|error| AppError::io("resolve channel root", error))?;
    ensure_existing_ancestor_inside(&channel_root, &parent.join(&id))?;
    std::fs::create_dir_all(&parent)
        .map_err(|error| AppError::io("create app install parent", error))?;
    let parent_canon = std::fs::canonicalize(&parent)
        .map_err(|error| AppError::io("resolve app install parent", error))?;
    if !parent_canon.starts_with(&channel_root) {
        return Err(AppError::new(
            codes::PATH_ESCAPE,
            "app install parent escapes the channel root (symlink?)",
        ));
    }
    let target_root = parent_canon.join(&id);

    let existing = std::fs::symlink_metadata(&target_root).ok();
    let has_installed_app = target_root.join("app").exists();
    if let Some(meta) = &existing {
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            return Err(AppError::new(
                codes::PATH_ESCAPE,
                "existing app target is not a real directory",
            ));
        }
        let existing_builtin = channel == AppChannel::Release
            && target_root.join(crate::catalog::BUILTIN_MARKER).is_file();
        if existing_builtin {
            return Err(AppError::new(
                codes::BUILTIN_APP,
                format!("app {id:?} is built in and cannot be replaced"),
            ));
        }
        if has_installed_app && !replace {
            return Err(AppError::new(
                codes::ALREADY_EXISTS,
                format!(
                    "app {id:?} is already installed at {}; pass replace=true to replace it",
                    key
                ),
            ));
        }
        if has_installed_app {
            // Explicit replacement must stop the old runtime first.
            let _ = runtime::stop_locked(inner, &key).await;
        }
    }

    let staging_root =
        parent_canon.join(format!(".staging-{}-{}", id, uuid::Uuid::new_v4().simple()));
    let staging_app = staging_root.join("app");
    let staging_data = staging_root.join("data");
    let cleanup = |root: &Path| {
        let _ = std::fs::remove_dir_all(root);
    };
    if let Err(error) = std::fs::create_dir_all(&staging_app)
        .and_then(|_| std::fs::create_dir_all(&staging_data))
        .map_err(|error| AppError::io("create staging directory", error))
    {
        cleanup(&staging_root);
        return Err(error);
    }
    if let Err(error) = copy_tree(&source_app, &staging_app) {
        cleanup(&staging_root);
        return Err(error);
    }
    // Preserve existing data across a replace or a restore of a data-only root.
    if existing.is_some() {
        let old_data = target_root.join("data");
        if old_data.is_dir() {
            if let Err(error) = copy_tree(&old_data, &staging_data) {
                cleanup(&staging_root);
                return Err(error);
            }
        }
    }

    let tokens = AppTokens::generate();
    let relative_path = relative_path_for(channel, task_context, &id);
    let staged = InstalledApp {
        key: key.clone(),
        manifest: manifest.clone(),
        channel,
        task_id: key.task_id(),
        root_dir: staging_root.clone(),
        app_dir: staging_app.clone(),
        data_dir: staging_data.clone(),
        relative_path,
        diagnostics: parsed.diagnostics.clone(),
        tokens: tokens.clone(),
        builtin: false,
        logo_rev: None,
    };
    if let Some(script) = manifest.scripts.install.as_deref() {
        let gateway_port = *inner.gateway_port.read().expect("gateway port lock");
        if let Err(error) = runtime::run_script(
            inner,
            &staged,
            "install",
            script,
            gateway_port,
            SCRIPT_TIMEOUT,
        )
        .await
        {
            cleanup(&staging_root);
            return Err(error);
        }
    }
    if channel == AppChannel::Dev {
        if let Err(error) = seed_dev_git_repo(inner, &staging_root, &target_root) {
            cleanup(&staging_root);
            return Err(error);
        }
    }

    // Atomic commit. On replacement move the old root aside first; on Windows
    // rename cannot overwrite a non-empty directory.
    let trash = if existing.is_some() {
        let trash = parent_canon.join(format!(".trash-{}-{}", id, uuid::Uuid::new_v4().simple()));
        if let Err(error) = std::fs::rename(&target_root, &trash) {
            cleanup(&staging_root);
            return Err(AppError::io("move old app aside", error));
        }
        Some(trash)
    } else {
        None
    };
    if let Err(error) = std::fs::rename(&staging_root, &target_root) {
        if let Some(trash) = &trash {
            let _ = std::fs::rename(trash, &target_root);
        }
        cleanup(&staging_root);
        return Err(AppError::io("commit app install", error));
    }
    if let Some(trash) = trash {
        let _ = std::fs::remove_dir_all(trash);
    }

    // Rescan so canonical paths, diagnostics and new tokens match disk. Drop
    // the old entry first so the replaced app receives fresh tokens.
    {
        let mut apps = inner.apps.write().expect("apps lock");
        apps.remove(&key);
    }
    scan_into(inner)?;
    // Keep the staging tokens so the install script and the running services
    // observe the same per-app credentials.
    {
        let mut apps = inner.apps.write().expect("apps lock");
        let Some(scanned) = apps.get(&key).cloned() else {
            return Err(AppError::new(
                codes::INVALID_MANIFEST,
                format!("installed app {id:?} was not visible after rescan"),
            ));
        };
        let mut final_app = (*scanned).clone();
        final_app.tokens = tokens;
        apps.insert(key.clone(), Arc::new(final_app));
    }
    let summary = {
        let apps = inner.apps.read().expect("apps lock");
        apps.get(&key)
            .map(|app| app.summary(AppStatus::Stopped, None))
            .ok_or_else(|| AppError::not_found(&key))?
    };
    let _ = inner.events.send(crate::types::AppEvent::CatalogChanged);
    let _ = inner
        .events
        .send(crate::types::AppEvent::StateChanged(summary.clone()));
    Ok(summary)
}

fn compute_key(
    _inner: &Arc<ManagerInner>,
    channel: AppChannel,
    task_context: Option<TaskContext>,
    id: &str,
) -> Result<AppKey, AppError> {
    match channel {
        AppChannel::Release => Ok(AppKey::release(id)),
        AppChannel::Dev => {
            let task_id = task_context.map(|ctx| ctx.task_id).ok_or_else(|| {
                AppError::new(
                    codes::TASK_REQUIRED,
                    "dev apps need a task; choose a task and retry",
                )
            })?;
            Ok(AppKey::dev(task_id, id))
        }
    }
}

fn target_root_for(
    config: &crate::catalog::AppConfig,
    channel: AppChannel,
    task_context: Option<TaskContext>,
    id: &str,
) -> Result<PathBuf, AppError> {
    let base = match channel {
        AppChannel::Release => config.release_root.clone(),
        AppChannel::Dev => {
            let task_id = task_context.map(|ctx| ctx.task_id).ok_or_else(|| {
                AppError::new(
                    codes::TASK_REQUIRED,
                    "dev apps need a task; choose a task and retry",
                )
            })?;
            if task_id <= 0 {
                return Err(AppError::new(
                    codes::INVALID_ARGUMENTS,
                    "task id must be positive",
                ));
            }
            config
                .workdir
                .join("tasks")
                .join(task_id.to_string())
                .join("apps")
        }
    };
    Ok(base.join(id))
}

fn relative_path_for(channel: AppChannel, task_context: Option<TaskContext>, id: &str) -> String {
    match channel {
        AppChannel::Release => format!("apps/{id}"),
        AppChannel::Dev => format!(
            "tasks/{}/apps/{id}",
            task_context.map(|ctx| ctx.task_id).unwrap_or_default()
        ),
    }
}

/// Find the deepest existing ancestor of `target` and require its canonical
/// path to stay under `base_canon`. Prevents a symlinked parent directory from
/// redirecting a scaffold or staging write outside the workspace.
fn ensure_existing_ancestor_inside(base_canon: &Path, target: &Path) -> Result<(), AppError> {
    let mut ancestor = target.to_path_buf();
    loop {
        if std::fs::symlink_metadata(&ancestor).is_ok() {
            let canonical = std::fs::canonicalize(&ancestor).map_err(|error| {
                AppError::new(
                    codes::PATH_ESCAPE,
                    format!("resolve {}: {error}", ancestor.display()),
                )
            })?;
            if !canonical.starts_with(base_canon) {
                return Err(AppError::new(
                    codes::PATH_ESCAPE,
                    format!(
                        "path {} escapes the allowed root (symlink?)",
                        ancestor.display()
                    ),
                ));
            }
            return Ok(());
        }
        match ancestor.parent() {
            Some(parent) if parent != ancestor => ancestor = parent.to_path_buf(),
            _ => {
                return Err(AppError::new(
                    codes::PATH_ESCAPE,
                    format!(
                        "cannot resolve an existing ancestor for {}",
                        target.display()
                    ),
                ))
            }
        }
    }
}

fn absolute_path(path: &Path) -> Result<PathBuf, AppError> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .map_err(|error| AppError::io("resolve current directory", error))
    }
}

fn path_inside(path: &Path, root: &Path) -> bool {
    path.starts_with(root)
}

fn remove_file_if_exists(path: &Path) -> Result<(), AppError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(AppError::io(format!("replace {}", path.display()), error)),
    }
}

/// Copy a directory tree without following symlinks. Symlinks in an app
/// package are rejected as a path-escape attempt.
pub(crate) fn copy_tree(source: &Path, target: &Path) -> Result<(), AppError> {
    let source = std::fs::canonicalize(source)
        .map_err(|error| AppError::io(format!("resolve {}", source.display()), error))?;
    let target_canon_root = ensure_real_dir(target)?;
    copy_tree_inner(&source, &target_canon_root, &target_canon_root)
}

fn copy_tree_inner(source: &Path, target: &Path, target_root: &Path) -> Result<(), AppError> {
    let mut entries: Vec<_> = std::fs::read_dir(source)
        .map_err(|error| AppError::io(format!("read {}", source.display()), error))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| AppError::io(format!("read {}", source.display()), error))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|error| AppError::io(format!("inspect {}", path.display()), error))?;
        let file_type = meta.file_type();
        if file_type.is_symlink() {
            return Err(AppError::new(
                codes::PATH_ESCAPE,
                format!(
                    "symlinks are not allowed in app packages: {}",
                    path.display()
                ),
            ));
        }
        let destination = target.join(entry.file_name());
        if file_type.is_dir() {
            std::fs::create_dir_all(&destination)
                .map_err(|error| AppError::io("create app directory", error))?;
            let dest_canon = std::fs::canonicalize(&destination)
                .map_err(|error| AppError::io("resolve app directory", error))?;
            if !dest_canon.starts_with(target_root) {
                return Err(AppError::new(
                    codes::PATH_ESCAPE,
                    "app directory escapes the staging root",
                ));
            }
            copy_tree_inner(&path, &dest_canon, target_root)?;
        } else if file_type.is_file() {
            std::fs::copy(&path, &destination).map_err(|error| {
                AppError::io(
                    format!("copy {} to {}", path.display(), destination.display()),
                    error,
                )
            })?;
        } else {
            return Err(AppError::new(
                codes::PATH_ESCAPE,
                format!("unsupported file type in app package: {}", path.display()),
            ));
        }
    }
    Ok(())
}

fn ensure_real_dir(path: &Path) -> Result<PathBuf, AppError> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_dir() => {}
        Ok(_) => {
            return Err(AppError::new(
                codes::PATH_ESCAPE,
                format!("{} is not a real directory", path.display()),
            ))
        }
        Err(error) => return Err(AppError::io(format!("inspect {}", path.display()), error)),
    }
    std::fs::canonicalize(path)
        .map_err(|error| AppError::io(format!("resolve {}", path.display()), error))
}

fn verify_app_roots(inner: &Arc<ManagerInner>, app: &InstalledApp) -> Result<(), AppError> {
    let config = inner.config.read().expect("app config lock").clone();
    let allowed = match app.channel {
        AppChannel::Release => config.release_root.clone(),
        AppChannel::Dev => config
            .workdir
            .join("tasks")
            .join(app.task_id.unwrap_or_default().to_string())
            .join("apps"),
    };
    let allowed = std::fs::canonicalize(&allowed).map_err(|error| {
        AppError::new(
            codes::PATH_ESCAPE,
            format!("resolve app install root: {error}"),
        )
    })?;
    let root = std::fs::canonicalize(&app.root_dir).map_err(|error| {
        AppError::new(
            codes::PATH_ESCAPE,
            format!("resolve app install root for {}: {error}", app.key),
        )
    })?;
    if !root.starts_with(&allowed) || root == allowed {
        return Err(AppError::new(
            codes::PATH_ESCAPE,
            format!("app {} is outside its channel root", app.key),
        ));
    }
    let app_dir = std::fs::canonicalize(&app.app_dir).map_err(|error| {
        AppError::new(
            codes::PATH_ESCAPE,
            format!("resolve app directory for {}: {error}", app.key),
        )
    })?;
    if !app_dir.starts_with(&root) || app_dir == root {
        return Err(AppError::new(
            codes::PATH_ESCAPE,
            format!("app {} directory escapes its root", app.key),
        ));
    }
    Ok(())
}

fn remove_directory_checked(path: &Path, container: &Path) -> Result<(), AppError> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|error| AppError::io(format!("inspect {}", path.display()), error))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Err(AppError::new(
            codes::PATH_ESCAPE,
            format!("refusing to delete non-directory {}", path.display()),
        ));
    }
    let canon = std::fs::canonicalize(path)
        .map_err(|error| AppError::io(format!("resolve {}", path.display()), error))?;
    let container = std::fs::canonicalize(container)
        .map_err(|error| AppError::io(format!("resolve {}", container.display()), error))?;
    if canon == container {
        std::fs::remove_dir_all(&canon)
            .map_err(|error| AppError::io(format!("delete {}", canon.display()), error))
    } else if canon.starts_with(&container) {
        std::fs::remove_dir_all(&canon)
            .map_err(|error| AppError::io(format!("delete {}", canon.display()), error))
    } else {
        Err(AppError::new(
            codes::PATH_ESCAPE,
            format!("refusing to delete path outside {}", container.display()),
        ))
    }
}

fn export_file_name(app: &InstalledApp) -> String {
    let safe_version: String = app
        .manifest
        .version
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    format!("{}-{}.zip", app.manifest.id, safe_version)
}

/// Build the zip bytes: only `app/`, never `data/`. Manifest `channel` is
/// guaranteed present even when the source manifest relied on inference.
fn export_app_bytes(app: &InstalledApp) -> Result<Vec<u8>, AppError> {
    let app_dir = std::fs::canonicalize(&app.app_dir)
        .map_err(|error| AppError::io("resolve app directory", error))?;
    if !app_dir.starts_with(&app.root_dir) {
        return Err(AppError::new(
            codes::PATH_ESCAPE,
            "app directory escapes its root",
        ));
    }
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    write_zip_dir(&mut writer, &app_dir, &app_dir, app.channel, options)?;
    let cursor = writer
        .finish()
        .map_err(|error| AppError::new(codes::IO, format!("finish zip: {error}")))?;
    Ok(cursor.into_inner())
}

fn write_zip_dir(
    writer: &mut ZipWriter<Cursor<Vec<u8>>>,
    root: &Path,
    dir: &Path,
    channel: AppChannel,
    options: SimpleFileOptions,
) -> Result<(), AppError> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|error| AppError::io(format!("read {}", dir.display()), error))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| AppError::io(format!("read {}", dir.display()), error))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|error| AppError::io(format!("inspect {}", path.display()), error))?;
        let file_type = meta.file_type();
        if file_type.is_symlink() {
            return Err(AppError::new(
                codes::PATH_ESCAPE,
                format!(
                    "app contains a symlink and cannot be exported: {}",
                    path.display()
                ),
            ));
        }
        let relative = path
            .strip_prefix(root)
            .map_err(|_| AppError::new(codes::PATH_ESCAPE, "path escaped app root"))?;
        let relative = relative.to_string_lossy().replace('\\', "/");
        let name = format!("app/{relative}");
        if file_type.is_dir() {
            writer
                .add_directory(format!("{name}/"), options)
                .map_err(|error| {
                    AppError::new(codes::IO, format!("zip directory {name}: {error}"))
                })?;
            write_zip_dir(writer, root, &path, channel, options)?;
        } else if file_type.is_file() {
            let bytes = if relative == "app.json" {
                manifest_with_channel(&path, channel)?
            } else {
                std::fs::read(&path)
                    .map_err(|error| AppError::io(format!("read {}", path.display()), error))?
            };
            writer
                .start_file(&name, options)
                .map_err(|error| AppError::new(codes::IO, format!("zip file {name}: {error}")))?;
            writer
                .write_all(&bytes)
                .map_err(|error| AppError::new(codes::IO, format!("zip write {name}: {error}")))?;
        } else {
            return Err(AppError::new(
                codes::PATH_ESCAPE,
                format!("unsupported file type in app: {}", path.display()),
            ));
        }
    }
    Ok(())
}

fn manifest_with_channel(path: &Path, channel: AppChannel) -> Result<Vec<u8>, AppError> {
    let raw = std::fs::read_to_string(path)
        .map_err(|error| AppError::io(format!("read {}", path.display()), error))?;
    let text = raw.trim_start_matches('\u{feff}');
    let mut value: Value = serde_json::from_str(text)
        .map_err(|error| AppError::invalid_manifest(format!("parse app.json: {error}")))?;
    if let Some(object) = value.as_object_mut() {
        if object.get("channel").is_none() {
            object.insert("channel".into(), json!(channel.as_str()));
        }
    }
    serde_json::to_vec_pretty(&value).map_err(|error| AppError::invalid_manifest(error.to_string()))
}

fn extract_zip(bytes: &[u8], temp_root: &Path) -> Result<(), AppError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| AppError::new(codes::INVALID_ZIP, format!("invalid zip: {error}")))?;
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(AppError::new(
            codes::INVALID_ZIP,
            format!(
                "zip has too many entries ({} > {MAX_ZIP_ENTRIES})",
                archive.len()
            ),
        ));
    }
    let mut manifest_count = 0usize;
    let mut total_written = 0u64;
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|error| {
            AppError::new(codes::INVALID_ZIP, format!("read zip entry: {error}"))
        })?;
        let raw_name = entry
            .name()
            .map_err(|error| AppError::new(codes::INVALID_ZIP, format!("zip entry name: {error}")))?
            .to_string();
        let normalized = validate_zip_entry_name(&raw_name)?;
        if entry.is_symlink()
            || entry
                .unix_mode()
                .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err(AppError::new(
                codes::ZIP_SLIP,
                format!("zip entry {raw_name:?} is a symlink"),
            ));
        }
        let first = normalized
            .iter()
            .next()
            .map(|part| part.as_str())
            .unwrap_or_default();
        if first != "app" {
            return Err(AppError::new(
                codes::INVALID_ZIP,
                format!("zip entry {raw_name:?} is outside the app/ package root"),
            ));
        }
        let joined = normalized.join("/");
        if joined.eq_ignore_ascii_case("app/app.json") {
            manifest_count += 1;
            if manifest_count > 1 {
                return Err(AppError::new(
                    codes::INVALID_ZIP,
                    "zip must contain exactly one app/app.json",
                ));
            }
        }
        let entry_size = entry.size();
        if entry_size > MAX_ZIP_ENTRY_BYTES {
            return Err(AppError::new(
                codes::PAYLOAD_TOO_LARGE,
                format!("zip entry {raw_name:?} exceeds {MAX_ZIP_ENTRY_BYTES} bytes"),
            ));
        }
        let is_dir = raw_name.ends_with('/');
        let target = temp_root.join(&joined);
        if !target.starts_with(temp_root) {
            return Err(AppError::new(
                codes::ZIP_SLIP,
                "zip entry slips outside target",
            ));
        }
        if is_dir {
            std::fs::create_dir_all(&target)
                .map_err(|error| AppError::io("create extracted directory", error))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| AppError::io("create extracted parent", error))?;
        }
        let mut out = std::fs::File::create(&target)
            .map_err(|error| AppError::io(format!("create {}", target.display()), error))?;
        let remaining = MAX_ZIP_TOTAL_BYTES.saturating_sub(total_written);
        let limit = MAX_ZIP_ENTRY_BYTES.min(remaining);
        let mut entry = entry;
        let mut limited = (&mut entry).take(limit + 1);
        let copied = std::io::copy(&mut limited, &mut out)
            .map_err(|error| AppError::io(format!("extract {raw_name:?}"), error))?;
        if copied > limit {
            return Err(AppError::new(
                codes::PAYLOAD_TOO_LARGE,
                format!("zip exceeds the extracted size limit near {raw_name:?}"),
            ));
        }
        total_written += copied;
    }
    if manifest_count == 0 {
        return Err(AppError::new(
            codes::INVALID_ZIP,
            "zip is missing app/app.json",
        ));
    }
    Ok(())
}

fn validate_zip_entry_name(raw: &str) -> Result<Vec<String>, AppError> {
    if raw.is_empty()
        || raw.contains('\0')
        || raw.contains('\\')
        || raw.starts_with('/')
        || (raw.as_bytes().len() >= 2
            && raw.as_bytes()[0].is_ascii_alphabetic()
            && raw.as_bytes()[1] == b':')
    {
        return Err(AppError::new(
            codes::ZIP_SLIP,
            format!("unsafe zip entry path {raw:?}"),
        ));
    }
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(AppError::new(
            codes::ZIP_SLIP,
            format!("unsafe zip entry path {raw:?}"),
        ));
    }
    let mut parts = Vec::new();
    for part in trimmed.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.contains(':') {
            return Err(AppError::new(
                codes::ZIP_SLIP,
                format!("unsafe zip entry path {raw:?}"),
            ));
        }
        parts.push(part.to_string());
    }
    Ok(parts)
}

const DEV_GITIGNORE: &str = "/data/\n";

/// Preserve an existing `.git` across replace; otherwise `git init` a new
/// repo at the staging root. Only used for the dev channel.
fn seed_dev_git_repo(
    inner: &ManagerInner,
    staging_root: &Path,
    target_root: &Path,
) -> Result<(), AppError> {
    let old_git = target_root.join(".git");
    if old_git.is_dir() {
        let dest = staging_root.join(".git");
        std::fs::create_dir_all(&dest)
            .map_err(|error| AppError::io("create staged .git", error))?;
        copy_tree(&old_git, &dest)?;
        write_dev_gitignore(staging_root)?;
        return Ok(());
    }
    init_dev_git_repo(inner, staging_root)
}

fn init_dev_git_repo(inner: &ManagerInner, root: &Path) -> Result<(), AppError> {
    write_dev_gitignore(root)?;
    if root.join(".git").is_dir() {
        return Ok(());
    }
    let program = git_program(inner);
    let mut command = Command::new(&program);
    command
        .args(["init", "--quiet"])
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    match command.output() {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(AppError::new(
                codes::SERVICE_FAILED,
                format!(
                    "git init failed in {}: {}",
                    root.display(),
                    if stderr.is_empty() {
                        output.status.to_string()
                    } else {
                        stderr
                    }
                ),
            ))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            tracing::warn!(
                git = %program.display(),
                path = %root.display(),
                "git not found; skipping git init for new dev app"
            );
            Ok(())
        }
        Err(error) => Err(AppError::io(
            format!("run git init in {}", root.display()),
            error,
        )),
    }
}

fn git_program(inner: &ManagerInner) -> PathBuf {
    if let Ok(config) = inner.config.read() {
        if let Some(git) = config
            .git
            .clone()
            .filter(|path| !path.as_os_str().is_empty())
        {
            return git;
        }
    }
    if let Some(value) = std::env::var_os("XGRASS_GIT") {
        if !value.is_empty() {
            return PathBuf::from(value);
        }
    }
    PathBuf::from("git")
}

fn write_dev_gitignore(root: &Path) -> Result<(), AppError> {
    let path = root.join(".gitignore");
    if path.is_file() {
        return Ok(());
    }
    std::fs::write(&path, DEV_GITIGNORE).map_err(|error| AppError::io("write .gitignore", error))
}

const SCAFFOLD_INDEX_HTML: &str = r#"<!doctype html>
<html lang="zh-CN">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover" />
    <title>{{APP_ID}}</title>
    <style>
      body { font-family: system-ui, sans-serif; margin: 0; padding: 32px; color: #1f2937; background: #f8fafc; }
      main { max-width: 640px; margin: 0 auto; background: #fff; border-radius: 12px; padding: 28px; box-shadow: 0 1px 3px rgba(0,0,0,.08); }
      code { background: #f1f5f9; padding: 2px 6px; border-radius: 4px; }
    </style>
  </head>
  <body>
    <main>
      <h1 data-i18n="title">{{APP_ID}}</h1>
      <p data-i18n="intro"></p>
      <p data-i18n="hint"></p>
    </main>
    <script>
      (function () {
        var COPY = {
          zh: {
            title: "{{APP_ID}}",
            intro: "这个开发应用是在当前任务工作区里脚手架生成的。",
            hint: "编辑 app/ui/index.html 与 app/app.json，然后从启动台打开。宿主切换语言时，这里的文案会跟着变。"
          },
          en: {
            title: "{{APP_ID}}",
            intro: "This dev app was scaffolded in its task workspace.",
            hint: "Edit app/ui/index.html and app/app.json, then open it from the Launchpad. Copy follows the host language live."
          }
        };
        var locale = "zh";
        function t(key) {
          var table = COPY[locale] || COPY.zh;
          return table[key] || COPY.zh[key] || key;
        }
        function applyLocale(next) {
          locale = next === "en" ? "en" : "zh";
          document.documentElement.lang = locale === "en" ? "en" : "zh-CN";
          document.title = t("title");
          var nodes = document.querySelectorAll("[data-i18n]");
          for (var i = 0; i < nodes.length; i += 1) {
            nodes[i].textContent = t(nodes[i].getAttribute("data-i18n"));
          }
        }
        applyLocale(locale);
        var marker = location.pathname.indexOf("/ui/");
        var base = marker === -1 ? "" : location.pathname.slice(0, marker);
        fetch(base + "/host/settings", { cache: "no-store" })
          .then(function (response) { return response.ok ? response.json() : null; })
          .then(function (settings) { if (settings) applyLocale(settings.locale); })
          .catch(function () { /* SSE delivers the snapshot when available */ });
        if (typeof EventSource === "function") {
          var source = new EventSource(base + "/host/settings/events");
          source.addEventListener("settings", function (event) {
            try { applyLocale(JSON.parse(event.data).locale); } catch (error) { /* ignore */ }
          });
          addEventListener("pagehide", function () { source.close(); });
        }
      })();
    </script>
  </body>
</html>
"#;

fn scaffold_readme(id: &str) -> String {
    format!(
        "# {id}\n\nDev app scaffolded under `tasks/{{taskId}}/apps/{id}`.\n\n- Manifest: `app/app.json`\n- UI: `app/ui/index.html`\n- Data directory (never exported): `data/`\n\nBefore editing or managing this app, load the built-in `app-development` skill (`skill` tool, name `app-development`) and use the `app` tool for lifecycle actions (`install` with `replace: true`, `start`, `stop`, `export`, `uninstall`). Never hand-write `$XGRASS_HOME/apps` or release roots. When changing the app UI, also load the built-in `ui-ux-pro-max` skill and follow `xgrass.md` in that skill directory so the look stays on host tokens.\n\nIn-app copy must ship zh and en, and must re-render when the host language changes (`GET .../host/settings` plus SSE `.../host/settings/events`). `app.json` `i18n` only localizes the Launchpad name/description.\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_entry_names_reject_slip_and_absolute_paths() {
        for bad in [
            "../app/app.json",
            "/app/app.json",
            "app/../../evil",
            "app\\..\\evil",
            "C:/app/app.json",
            "app//app.json",
            "app/./app.json",
            "",
        ] {
            assert!(validate_zip_entry_name(bad).is_err(), "{bad}");
        }
        assert_eq!(
            validate_zip_entry_name("app/ui/index.html").unwrap(),
            vec!["app", "ui", "index.html"]
        );
        assert_eq!(validate_zip_entry_name("app/").unwrap(), vec!["app"]);
    }
}
