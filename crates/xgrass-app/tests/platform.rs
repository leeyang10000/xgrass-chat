use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};
use xgrass_app::{
    AppChannel, AppConfig, AppKey, AppManager, AppMessageRecord, AppStatus, TaskContext,
};

fn temp_root(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xgrass-app-test-{}-{}-{}",
        label,
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn manager_for(root: &Path) -> AppManager {
    AppManager::new(AppConfig::new(root.join("home/apps"), root.join("work"))).unwrap()
}

fn manifest(id: &str, channel: &str, extra: Value) -> Value {
    let mut base = json!({
        "id": id,
        "name": format!("App {id}"),
        "version": "0.1.0",
        "description": "test app",
        "channel": channel,
        "ui": { "type": "static", "entry": "ui/index.html" }
    });
    if let (Some(object), Some(extra)) = (base.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            object.insert(key.clone(), value.clone());
        }
        if extra.get("ui").is_some() {
            // already replaced above
        }
    }
    base
}

fn write_source(source: &Path, manifest: &Value, files: &[(&str, &str)]) {
    let app = source.join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        serde_json::to_string_pretty(manifest).unwrap(),
    )
    .unwrap();
    for (relative, content) in files {
        let path = app.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.local_addr().unwrap().port()
}

fn node_available() -> bool {
    std::process::Command::new("node")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn python_available() -> bool {
    for name in ["python", "python3"] {
        if std::process::Command::new(name)
            .args(["-c", "import http.server"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
        {
            return true;
        }
    }
    false
}

fn git_available() -> bool {
    std::process::Command::new("git")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

async fn process_alive(pid: u32) -> bool {
    let status = tokio::process::Command::new("node")
        .arg("-e")
        .arg(format!(
            "try{{process.kill({pid},0)}}catch(e){{process.exit(1)}}"
        ))
        .status()
        .await
        .unwrap();
    status.success()
}

const HTTP_SERVER_JS: &str = r#"
const http = require('http');
const fs = require('fs');
const path = require('path');
const port = Number(process.argv[2]);
const data = process.env.XGRASS_APP_DATA;
fs.mkdirSync(data, { recursive: true });
fs.writeFileSync(path.join(data, 'env.json'), JSON.stringify({
  id: process.env.XGRASS_APP_ID,
  key: process.env.XGRASS_APP_KEY,
  appDir: process.env.XGRASS_APP_DIR,
  data,
  channel: process.env.XGRASS_APP_CHANNEL,
  token: process.env.XGRASS_APP_TOKEN,
  messageToken: process.env.XGRASS_APP_MESSAGE_TOKEN,
  mcpToken: process.env.XGRASS_APP_MCP_TOKEN,
  agentUrl: process.env.XGRASS_AGENT_URL,
  cwd: process.cwd(),
}));
fs.writeFileSync(path.join(data, 'pid.txt'), String(process.pid));
const server = http.createServer((req, res) => {
  if (req.url === '/health') { res.statusCode = 200; res.end('healthy'); return; }
  res.statusCode = 200;
  res.end('<html><body>app service</body></html>');
});
server.listen(port, '127.0.0.1');
setInterval(() => {}, 1000);
"#;

const HTTP_SERVER_PY: &str = r#"
import json, os, sys
from http.server import BaseHTTPRequestHandler, HTTPServer

port = int(sys.argv[1])
data = os.environ["XGRASS_APP_DATA"]
os.makedirs(data, exist_ok=True)
with open(os.path.join(data, "env.json"), "w", encoding="utf-8") as handle:
    json.dump({
        "id": os.environ.get("XGRASS_APP_ID"),
        "key": os.environ.get("XGRASS_APP_KEY"),
        "channel": os.environ.get("XGRASS_APP_CHANNEL"),
        "token": os.environ.get("XGRASS_APP_TOKEN"),
        "cwd": os.getcwd(),
        "runtime": "python",
    }, handle)
with open(os.path.join(data, "pid.txt"), "w", encoding="utf-8") as handle:
    handle.write(str(os.getpid()))

class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"healthy")
    def log_message(self, *_args):
        pass

HTTPServer(("127.0.0.1", port), Handler).serve_forever()
"#;

#[tokio::test]
async fn scans_both_channels_with_same_id_and_isolates_bad_manifests() {
    let root = temp_root("scan");
    let release_root = root.join("home/apps");
    let workdir = root.join("work");
    // Release copy
    write_source(
        &release_root.join("demo"),
        &manifest("demo", "release", json!({})),
        &[("ui/index.html", "<h1>release</h1>")],
    );
    // Dev copy with the same id in task 5
    write_source(
        &workdir.join("tasks/5/apps/demo"),
        &manifest("demo", "dev", json!({})),
        &[("ui/index.html", "<h1>dev</h1>")],
    );
    // Broken app must not block the rest.
    let bad = release_root.join("broken/app");
    std::fs::create_dir_all(&bad).unwrap();
    std::fs::write(bad.join("app.json"), "{ not json").unwrap();

    let manager = manager_for(&root);
    let list = manager.list();
    let keys: Vec<&str> = list.apps.iter().map(|app| app.key.as_str()).collect();
    assert!(keys.contains(&"release:demo"));
    assert!(keys.contains(&"dev:5:demo"));
    assert!(!keys.contains(&"release:broken"));
    assert!(list
        .diagnostics
        .iter()
        .any(|diag| diag.path.contains("broken") && diag.message.contains("parse")));
    let release = manager
        .get(&AppKey::release("demo"))
        .expect("release summary");
    assert_eq!(release.channel, AppChannel::Release);
    assert_eq!(release.status, AppStatus::Stopped);
    assert_eq!(release.path, "apps/demo");
    let dev = manager.get(&AppKey::dev(5, "demo")).expect("dev summary");
    assert_eq!(dev.channel, AppChannel::Dev);
    assert_eq!(dev.task_id, Some(5));
    assert_eq!(dev.path, "tasks/5/apps/demo");

    // Rescanning keeps the same tokens/state without losing apps.
    let before = release.key;
    manager.rescan().unwrap();
    assert_eq!(manager.get(&AppKey::release("demo")).unwrap().key, before);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn manifest_channel_must_match_install_root() {
    let root = temp_root("channel");
    let manager = manager_for(&root);
    let source = root.join("src");
    write_source(
        &source,
        &manifest("demo", "dev", json!({})),
        &[("ui/index.html", "ok")],
    );
    let error = manager
        .install(&source, AppChannel::Release, None)
        .await
        .unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::INVALID_CHANNEL);
    // Dev without task context is rejected before touching disk.
    let error = manager
        .install(&source, AppChannel::Dev, None)
        .await
        .unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::TASK_REQUIRED);
    let summary = manager
        .install(&source, AppChannel::Dev, Some(TaskContext::new(11)))
        .await
        .unwrap();
    assert_eq!(summary.key, "dev:11:demo");
    assert!(root.join("work/tasks/11/apps/demo/app/app.json").is_file());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn install_is_atomic_runs_install_script_and_requires_explicit_replace() {
    let root = temp_root("install");
    let manager = manager_for(&root);
    let source = root.join("src");
    write_source(
        &source,
        &manifest(
            "demo",
            "release",
            json!({
                "scripts": { "install": "install.js" }
            }),
        ),
        &[
            ("ui/index.html", "v1"),
            (
                "install.js",
                "const fs=require('fs');const path=require('path');fs.writeFileSync(path.join(process.cwd(),'built.txt'),'built');fs.writeFileSync(path.join(process.env.XGRASS_APP_DATA,'install-ran.txt'),process.env.XGRASS_APP_CHANNEL);",
            ),
        ],
    );
    let summary = manager
        .install(&source, AppChannel::Release, None)
        .await
        .unwrap();
    assert_eq!(summary.key, "release:demo");
    let target = root.join("home/apps/demo");
    assert!(target.join("app/built.txt").is_file());
    assert_eq!(
        std::fs::read_to_string(target.join("data/install-ran.txt")).unwrap(),
        "release"
    );
    // A data file survives a replace.
    std::fs::write(target.join("data/user.txt"), "keep me").unwrap();

    // Default install refuses an existing target.
    let mut updated = manifest("demo", "release", json!({}));
    updated["version"] = json!("0.2.0");
    write_source(&source, &updated, &[("ui/index.html", "v2")]);
    let error = manager
        .install(&source, AppChannel::Release, None)
        .await
        .unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::ALREADY_EXISTS);

    let replaced = manager
        .install_with_options(&source, AppChannel::Release, None, true)
        .await
        .unwrap();
    assert_eq!(replaced.version, "0.2.0");
    assert_eq!(
        std::fs::read_to_string(target.join("app/ui/index.html")).unwrap(),
        "v2"
    );
    assert_eq!(
        std::fs::read_to_string(target.join("data/user.txt")).unwrap(),
        "keep me"
    );
    // No staging directories leak. Inbox WAL files next to the catalog are
    // expected; only `.staging-*` / `.trash-*` would mean a failed commit.
    let leftovers: Vec<_> = std::fs::read_dir(root.join("home/apps"))
        .unwrap()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with(".staging-") || name.starts_with(".trash-")
        })
        .collect();
    assert!(leftovers.is_empty(), "staging leaked: {leftovers:?}");

    // A failing install script cleans up its staging dir and leaves no target.
    let failing = root.join("failing");
    write_source(
        &failing,
        &manifest(
            "failer",
            "release",
            json!({ "scripts": { "install": "install.js" } }),
        ),
        &[("ui/index.html", "x"), ("install.js", "process.exit(3);")],
    );
    let error = manager
        .install(&failing, AppChannel::Release, None)
        .await
        .unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::SERVICE_FAILED);
    assert!(!root.join("home/apps/failer").exists());
    assert!(manager.get(&AppKey::release("failer")).is_err());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn export_import_round_trip_keeps_channel_and_never_contains_data() {
    let root = temp_root("zip");
    let manager = manager_for(&root);
    let source = root.join("src");
    // Legacy manifest without `channel`: install infers from the target.
    let mut legacy = manifest("demo", "release", json!({}));
    legacy.as_object_mut().unwrap().remove("channel");
    write_source(
        &source,
        &legacy,
        &[
            ("ui/index.html", "<h1>zipped</h1>"),
            ("scripts/tool.js", "console.log(1)"),
        ],
    );
    let summary = manager
        .install(&source, AppChannel::Release, None)
        .await
        .unwrap();
    assert!(!summary.diagnostics.is_empty());
    let target = root.join("home/apps/demo");
    std::fs::write(target.join("data/secret.txt"), "do not ship").unwrap();

    // Export refuses a destination inside the app's own directory.
    let error = manager
        .export(&AppKey::release("demo"), &target.join("data/out.zip"))
        .unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::PATH_ESCAPE);
    let error = manager
        .export(&AppKey::release("demo"), &target.join("app/out.zip"))
        .unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::PATH_ESCAPE);

    let destination = root.join("out.zip");
    let exported = manager
        .export(&AppKey::release("demo"), &destination)
        .unwrap();
    assert_eq!(exported.file_name, "demo-0.1.0.zip");
    assert!(destination.is_file());

    let bytes = std::fs::read(&destination).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes.clone())).unwrap();
    let mut names = Vec::new();
    for index in 0..archive.len() {
        names.push(archive.by_index(index).unwrap().name().unwrap().to_string());
    }
    assert!(names.iter().all(|name| !name.contains("data")));
    assert!(names.contains(&"app/ui/index.html".to_string()));
    assert!(names.contains(&"app/app.json".to_string()));
    let mut manifest_entry = archive.by_name("app/app.json").unwrap();
    let mut manifest_text = String::new();
    manifest_entry.read_to_string(&mut manifest_text).unwrap();
    let manifest_json: Value = serde_json::from_str(&manifest_text).unwrap();
    assert_eq!(manifest_json["channel"], "release");

    // Uninstall keeps the data directory; a later import restores the app.
    manager
        .uninstall(&AppKey::release("demo"), false)
        .await
        .unwrap();
    let imported = manager.import_zip(&bytes, None).await.unwrap();
    assert_eq!(imported.key, "release:demo");
    assert_eq!(imported.status, AppStatus::Stopped);
    assert_eq!(
        std::fs::read_to_string(root.join("home/apps/demo/data/secret.txt")).unwrap(),
        "do not ship"
    );
    // Import refuses to overwrite an existing app implicitly.
    let error = manager.import_zip(&bytes, None).await.unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::ALREADY_EXISTS);

    // A dev zip requires a task id and then lands under that task.
    let dev_source = root.join("dev-src");
    write_source(
        &dev_source,
        &manifest("devdemo", "dev", json!({})),
        &[("ui/index.html", "dev")],
    );
    manager
        .install(&dev_source, AppChannel::Dev, Some(TaskContext::new(3)))
        .await
        .unwrap();
    let (_, dev_bytes) = manager.export_bytes(&AppKey::dev(3, "devdemo")).unwrap();
    let error = manager.import_zip(&dev_bytes, None).await.unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::TASK_REQUIRED);
    let error = manager.import_zip(&dev_bytes, Some(0)).await.unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::TASK_REQUIRED);
    // Remove the existing dev copy so import can create it in another task.
    manager
        .uninstall(&AppKey::dev(3, "devdemo"), false)
        .await
        .unwrap();
    let imported_dev = manager.import_zip(&dev_bytes, Some(9)).await.unwrap();
    assert_eq!(imported_dev.key, "dev:9:devdemo");
    assert_eq!(imported_dev.channel, AppChannel::Dev);
    assert!(root
        .join("work/tasks/9/apps/devdemo/app/app.json")
        .is_file());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn manifest_host_requirements_are_checked_on_install_and_exposed_in_summary() {
    let root = temp_root("manifest-requirements");
    let manager = manager_for(&root);

    // Omitted requirements still install and expose empty defaults.
    let plain = root.join("plain-source");
    write_source(
        &plain,
        &manifest("plainapp", "release", json!({})),
        &[("ui/index.html", "plain")],
    );
    let summary = manager
        .install(&plain, AppChannel::Release, None)
        .await
        .unwrap();
    assert!(summary.xgrass_chat_version_requirement.is_none());
    assert!(summary.platforms.is_empty());
    assert!(summary.hardware.is_none());

    // Valid requirement, all platforms and current arch succeed and stay on
    // the summary for list/get.
    let valid = root.join("valid-source");
    let valid_manifest = manifest(
        "validapp",
        "release",
        json!({
            "xgrassChatVersionRequirement": ">=0.1.0",
            "platforms": ["windows", "macos", "linux"],
            "hardware": {
                "arch": [std::env::consts::ARCH],
                "minMemoryMb": 512,
                "description": "camera optional"
            }
        }),
    );
    write_source(&valid, &valid_manifest, &[("ui/index.html", "valid")]);
    let summary = manager
        .install(&valid, AppChannel::Release, None)
        .await
        .unwrap();
    assert_eq!(
        summary.xgrass_chat_version_requirement.as_deref(),
        Some(">=0.1.0")
    );
    assert_eq!(summary.platforms.len(), 3);
    let hardware = summary.hardware.expect("hardware summary");
    assert_eq!(hardware.arch, vec![std::env::consts::ARCH.to_string()]);
    assert_eq!(hardware.min_memory_mb, Some(512));
    let listed = manager.get(&AppKey::release("validapp")).unwrap();
    assert_eq!(listed.platforms.len(), 3);
    assert_eq!(
        listed.xgrass_chat_version_requirement.as_deref(),
        Some(">=0.1.0")
    );

    // Host version requirement newer than this host is rejected.
    let future = root.join("future-source");
    write_source(
        &future,
        &manifest(
            "futureapp",
            "release",
            json!({ "xgrassChatVersionRequirement": ">=99.0.0" }),
        ),
        &[("ui/index.html", "future")],
    );
    let error = manager
        .install(&future, AppChannel::Release, None)
        .await
        .unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::INVALID_MANIFEST);
    assert!(error.message.contains(">=99.0.0"), "{}", error.message);
    assert!(manager.get(&AppKey::release("futureapp")).is_err());

    // A declared platform list that excludes the current OS is rejected.
    let other_platform = match std::env::consts::OS {
        "windows" => "linux",
        "linux" => "macos",
        _ => "windows",
    };
    let platform = root.join("platform-source");
    write_source(
        &platform,
        &manifest(
            "platformapp",
            "release",
            json!({ "platforms": [other_platform] }),
        ),
        &[("ui/index.html", "platform")],
    );
    let error = manager
        .install(&platform, AppChannel::Release, None)
        .await
        .unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::INVALID_MANIFEST);
    assert!(error.message.contains(other_platform), "{}", error.message);
    assert!(manager.get(&AppKey::release("platformapp")).is_err());

    // Invalid requirement syntax is rejected at manifest parse time.
    let invalid = root.join("invalid-source");
    write_source(
        &invalid,
        &manifest(
            "invalidapp",
            "release",
            json!({ "xgrassChatVersionRequirement": "not a requirement" }),
        ),
        &[("ui/index.html", "invalid")],
    );
    let error = manager
        .install(&invalid, AppChannel::Release, None)
        .await
        .unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::INVALID_MANIFEST);

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn import_rejects_zip_slip_and_missing_manifest() {
    let root = temp_root("zipslip");
    let manager = manager_for(&root);
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    writer.start_file("app/app.json", options).unwrap();
    use std::io::Write;
    let manifest_text = manifest("slip", "release", json!({})).to_string();
    writer.write_all(manifest_text.as_bytes()).unwrap();
    writer.start_file("app/../../evil.txt", options).unwrap();
    writer.write_all(b"escaped").unwrap();
    writer.start_file("data/secret.txt", options).unwrap();
    writer.write_all(b"nope").unwrap();
    let cursor = writer.finish().unwrap();
    let error = manager
        .import_zip(&cursor.into_inner(), None)
        .await
        .unwrap_err();
    assert!(
        matches!(
            error.code.as_str(),
            xgrass_app::codes::ZIP_SLIP | xgrass_app::codes::INVALID_ZIP
        ),
        "{error:?}"
    );
    assert!(!root.join("evil.txt").exists());
    assert!(!root.join("home/apps/slip").exists());

    // Missing app/app.json
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer.start_file("app/ui/index.html", options).unwrap();
    writer.write_all(b"hi").unwrap();
    let bytes = writer.finish().unwrap().into_inner();
    let error = manager.import_zip(&bytes, None).await.unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::INVALID_ZIP);

    // Missing channel cannot be inferred from zip paths.
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer.start_file("app/app.json", options).unwrap();
    let mut no_channel = manifest("nochan", "release", json!({}));
    no_channel.as_object_mut().unwrap().remove("channel");
    writer.write_all(no_channel.to_string().as_bytes()).unwrap();
    let bytes = writer.finish().unwrap().into_inner();
    let error = manager.import_zip(&bytes, None).await.unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::INVALID_CHANNEL);

    // Zip symlink entries are refused even when the name is inside app/.
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer.start_file("app/app.json", options).unwrap();
    writer
        .write_all(
            manifest("link", "release", json!({}))
                .to_string()
                .as_bytes(),
        )
        .unwrap();
    writer
        .add_symlink("app/escape", "../outside", options)
        .unwrap();
    let bytes = writer.finish().unwrap().into_inner();
    let error = manager.import_zip(&bytes, None).await.unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::ZIP_SLIP);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn uninstall_keeps_data_by_default_and_purges_only_when_asked() {
    let root = temp_root("uninstall");
    let manager = manager_for(&root);
    let source = root.join("src");
    write_source(
        &source,
        &manifest("demo", "release", json!({})),
        &[("ui/index.html", "ok")],
    );
    manager
        .install(&source, AppChannel::Release, None)
        .await
        .unwrap();
    let target = root.join("home/apps/demo");
    std::fs::write(target.join("data/keep.txt"), "kept").unwrap();
    let summary = manager
        .uninstall(&AppKey::release("demo"), false)
        .await
        .unwrap();
    assert_eq!(summary.status, AppStatus::Uninstalled);
    assert!(!target.join("app").exists());
    assert_eq!(
        std::fs::read_to_string(target.join("data/keep.txt")).unwrap(),
        "kept"
    );
    assert!(manager.get(&AppKey::release("demo")).is_err());

    manager
        .install(&source, AppChannel::Release, None)
        .await
        .unwrap();
    assert!(target.join("data/keep.txt").is_file());
    manager
        .uninstall(&AppKey::release("demo"), true)
        .await
        .unwrap();
    assert!(!target.exists());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn scaffold_creates_dev_app_under_task_and_refuses_release() {
    let root = temp_root("scaffold");
    let manager = manager_for(&root);
    let summary = manager.scaffold_dev(4, "hello-app").unwrap();
    assert_eq!(summary.key, "dev:4:hello-app");
    assert_eq!(summary.channel, AppChannel::Dev);
    assert_eq!(summary.status, AppStatus::Stopped);
    assert!(root
        .join("work/tasks/4/apps/hello-app/app/ui/index.html")
        .is_file());
    let index = std::fs::read_to_string(
        root.join("work/tasks/4/apps/hello-app/app/ui/index.html"),
    )
    .unwrap();
    assert!(index.contains("data-i18n"));
    assert!(index.contains("/host/settings"));
    assert!(index.contains("host/settings/events"));
    let manifest = std::fs::read_to_string(
        root.join("work/tasks/4/apps/hello-app/app/app.json"),
    )
    .unwrap();
    assert!(manifest.contains("\"i18n\""));
    assert!(!root.join("home/apps/hello-app").exists());
    assert!(manager.scaffold_dev(4, "hello-app").is_err());
    assert!(manager.scaffold_dev(4, "Bad Id").is_err());
    // The scanned catalog immediately sees the scaffold.
    assert_eq!(
        manager.get(&AppKey::dev(4, "hello-app")).unwrap().key,
        "dev:4:hello-app"
    );
    let app_root = root.join("work/tasks/4/apps/hello-app");
    assert!(
        app_root.join(".git").is_dir() || !git_available(),
        "scaffold should git init when git is on PATH"
    );
    assert_eq!(
        std::fs::read_to_string(app_root.join(".gitignore")).unwrap(),
        "/data/\n"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn inbox_survives_manager_restart_until_drained() {
    let root = temp_root("inbox-persist");
    let manager = manager_for(&root);
    let record = AppMessageRecord {
        id: "kept-on-restart".into(),
        app_key: "release:demo".into(),
        app_id: "demo".into(),
        app_name: "Demo".into(),
        app_icon: None,
        app_channel: AppChannel::Release,
        app_task_id: None,
        text: "hello after reboot".into(),
        markdown: None,
        metadata: None,
        timestamp: 42,
    };
    manager.inbox().push(record.clone()).unwrap();
    assert_eq!(manager.inbox().len(), 1);
    drop(manager);

    let manager = manager_for(&root);
    assert_eq!(manager.inbox().len(), 1);
    let drained = manager.drain_inbox();
    assert_eq!(drained.len(), 1);
    assert_eq!(drained[0].id, "kept-on-restart");
    assert_eq!(drained[0].text, "hello after reboot");
    drop(manager);

    let manager = manager_for(&root);
    assert!(manager.inbox().is_empty());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn install_new_dev_app_initializes_git_and_keeps_it_on_replace() {
    let root = temp_root("dev-git");
    let manager = manager_for(&root);
    let source = root.join("src");
    write_source(
        &source,
        &manifest("gitapp", "dev", json!({})),
        &[("ui/index.html", "ok")],
    );
    manager
        .install(&source, AppChannel::Dev, Some(TaskContext::new(8)))
        .await
        .unwrap();
    let app_root = root.join("work/tasks/8/apps/gitapp");
    let git_dir = app_root.join(".git");
    if git_available() {
        assert!(git_dir.is_dir());
        std::fs::write(git_dir.join("HEAD.marker"), "keep-me").unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(app_root.join(".gitignore")).unwrap(),
        "/data/\n"
    );

    std::fs::write(source.join("app/ui/index.html"), "updated").unwrap();
    manager
        .install_with_options(&source, AppChannel::Dev, Some(TaskContext::new(8)), true)
        .await
        .unwrap();
    if git_available() {
        assert_eq!(
            std::fs::read_to_string(git_dir.join("HEAD.marker")).unwrap(),
            "keep-me"
        );
    }
    assert_eq!(
        std::fs::read_to_string(app_root.join("app/ui/index.html")).unwrap(),
        "updated"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn builtin_apps_seed_upgrade_keep_data_and_reject_uninstall_or_replace() {
    let root = temp_root("builtin");
    let release_root = root.join("home/apps");
    let workdir = root.join("work");
    let builtin = root.join("builtin");
    let manifest_v1 = json!({
        "id": "terminal",
        "name": "Terminal",
        "version": "0.1.0",
        "description": "built-in terminal",
        "channel": "release",
        "icon": "💻",
        "category": "system",
        "ui": { "type": "static", "entry": "ui/index.html" },
        "host": { "pty": true },
        "mcp": [{ "name": "pty", "command": "host", "args": [] }]
    });
    write_source(
        &builtin.join("terminal"),
        &manifest_v1,
        &[("ui/index.html", "v1")],
    );
    let config = AppConfig::new(&release_root, &workdir).with_builtin_apps(&builtin);
    let manager = AppManager::new(config.clone()).unwrap();
    let key = AppKey::release("terminal");
    let summary = manager.get(&key).unwrap();
    assert!(summary.builtin);
    assert_eq!(summary.version, "0.1.0");
    assert!(release_root.join("terminal/.builtin").is_file());
    assert!(release_root.join("terminal/data").is_dir());
    assert_eq!(
        std::fs::read_to_string(release_root.join("terminal/app/ui/index.html")).unwrap(),
        "v1"
    );
    std::fs::write(release_root.join("terminal/data/user.txt"), "keep me").unwrap();

    // Same/older bundled version is a no-op; a newer bundled version replaces
    // only app/ and preserves data/.
    let manager = {
        drop(manager);
        AppManager::new(config.clone()).unwrap()
    };
    assert_eq!(manager.get(&key).unwrap().version, "0.1.0");

    let mut manifest_v2 = manifest_v1.clone();
    manifest_v2["version"] = json!("0.2.0");
    write_source(
        &builtin.join("terminal"),
        &manifest_v2,
        &[("ui/index.html", "v2")],
    );
    let manager = {
        drop(manager);
        AppManager::new(config.clone()).unwrap()
    };
    assert_eq!(manager.get(&key).unwrap().version, "0.2.0");
    assert_eq!(
        std::fs::read_to_string(release_root.join("terminal/app/ui/index.html")).unwrap(),
        "v2"
    );
    assert_eq!(
        std::fs::read_to_string(release_root.join("terminal/data/user.txt")).unwrap(),
        "keep me"
    );
    assert!(manager.get(&key).unwrap().builtin);

    // Built-in apps cannot be exported through either export path.
    let export_error = manager
        .export(&key, &root.join("builtin-export.zip"))
        .unwrap_err();
    assert_eq!(export_error.code, xgrass_app::codes::BUILTIN_APP);
    assert!(
        export_error.message.contains("cannot be exported"),
        "{}",
        export_error.message
    );
    let export_bytes_error = manager.export_bytes(&key).unwrap_err();
    assert_eq!(export_bytes_error.code, xgrass_app::codes::BUILTIN_APP);
    assert!(!root.join("builtin-export.zip").exists());

    // Uninstall and replace (directory or zip) are refused for builtin apps.
    let error = manager.uninstall(&key, true).await.unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::BUILTIN_APP);
    assert!(release_root.join("terminal/app/app.json").is_file());
    assert!(release_root.join("terminal/data/user.txt").is_file());

    let replacement = root.join("replacement");
    let mut manifest_v3 = manifest("terminal", "release", json!({}));
    manifest_v3["version"] = json!("0.3.0");
    write_source(&replacement, &manifest_v3, &[("ui/index.html", "v3")]);
    let error = manager
        .install_with_options(&replacement, AppChannel::Release, None, true)
        .await
        .unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::BUILTIN_APP);
    assert_eq!(
        std::fs::read_to_string(release_root.join("terminal/app/ui/index.html")).unwrap(),
        "v2"
    );

    let mut zip_bytes = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut zip_bytes);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("app/app.json", options).unwrap();
        use std::io::Write as _;
        writer
            .write_all(serde_json::to_string(&manifest_v3).unwrap().as_bytes())
            .unwrap();
        writer.start_file("app/ui/index.html", options).unwrap();
        writer.write_all(b"v3-from-zip").unwrap();
        writer.finish().unwrap();
    }
    let error = manager
        .import_zip(zip_bytes.get_ref(), None)
        .await
        .unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::BUILTIN_APP);

    // A pre-existing app without the .builtin marker is never overwritten.
    let conflict_root = temp_root("builtin-conflict");
    let conflict_release = conflict_root.join("home/apps");
    write_source(
        &conflict_release.join("terminal"),
        &manifest_v1,
        &[("ui/index.html", "custom-user-app")],
    );
    let conflict = AppManager::new(
        AppConfig::new(&conflict_release, conflict_root.join("work")).with_builtin_apps(&builtin),
    )
    .unwrap();
    let summary = conflict.get(&AppKey::release("terminal")).unwrap();
    assert!(!summary.builtin);
    assert_eq!(summary.version, "0.1.0");
    assert_eq!(
        std::fs::read_to_string(conflict_release.join("terminal/app/ui/index.html")).unwrap(),
        "custom-user-app"
    );
    assert!(conflict
        .diagnostics()
        .iter()
        .any(|diagnostic| diagnostic.message.contains("not marked .builtin")));

    // Host capabilities are reserved for seeded built-in apps: an ordinary
    // install of the same manifest is rejected.
    let ordinary_root = temp_root("host-reserved");
    let ordinary = AppManager::new(AppConfig::new(
        ordinary_root.join("home/apps"),
        ordinary_root.join("work"),
    ))
    .unwrap();
    let source = ordinary_root.join("src-host");
    write_source(&source, &manifest_v1, &[("ui/index.html", "host attempt")]);
    let error = ordinary
        .install(&source, AppChannel::Release, None)
        .await
        .unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::INVALID_MANIFEST);
    assert!(error.message.contains("reserved for built-in apps"));
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(conflict_root);
    let _ = std::fs::remove_dir_all(ordinary_root);
}

#[tokio::test]
async fn runtime_starts_http_service_with_env_waits_stops_and_shuts_down() {
    if !node_available() {
        eprintln!("skipping runtime test: node is not available");
        return;
    }
    let root = temp_root("runtime");
    let manager = std::sync::Arc::new(manager_for(&root));
    manager.start_gateway().await.unwrap();
    let port = free_port();
    let source = root.join("src");
    write_source(
        &source,
        &manifest(
            "web",
            "release",
            json!({
                "services": [{
                    "id": "server",
                    "runtime": "node",
                    "script": "server.js",
                    "args": [port.to_string()],
                    "port": port,
                    "waitFor": { "type": "http", "path": "/health", "timeoutMs": 5000 }
                }],
                "mcp": [{ "name": "tools", "command": "node", "args": ["mcp.js"], "env": { "CUSTOM": "1" } }],
                "skills": ["skills/demo/SKILL.md"]
            }),
        ),
        &[
            ("ui/index.html", "<h1>web</h1>"),
            ("server.js", HTTP_SERVER_JS),
            (
                "skills/demo/SKILL.md",
                "---\nname: demo-skill\ndescription: Demo skill\n---\nDo demo things.\n",
            ),
        ],
    );
    manager
        .install(&source, AppChannel::Release, None)
        .await
        .unwrap();
    let key = AppKey::release("web");
    let summary = manager.start(&key).await.unwrap();
    assert_eq!(summary.status, AppStatus::Running);

    // Service receives the documented environment.
    let env_path = root.join("home/apps/web/data/env.json");
    let mut env = Value::Null;
    for _ in 0..100 {
        if let Ok(text) = std::fs::read_to_string(&env_path) {
            env = serde_json::from_str(&text).unwrap_or(Value::Null);
            if !env.is_null() {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(env["id"], "web");
    assert_eq!(env["key"], "release:web");
    assert_eq!(env["channel"], "release");
    assert_eq!(
        std::fs::canonicalize(env["cwd"].as_str().unwrap()).unwrap(),
        std::fs::canonicalize(root.join("home/apps/web/app")).unwrap()
    );
    assert!(env["token"].as_str().is_some_and(|v| v.len() > 10));
    assert_ne!(env["token"], env["messageToken"]);
    assert_ne!(env["messageToken"], env["mcpToken"]);
    assert!(env["agentUrl"]
        .as_str()
        .unwrap()
        .starts_with("http://127.0.0.1:"));
    let pid: u32 = std::fs::read_to_string(root.join("home/apps/web/data/pid.txt"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(process_alive(pid).await);

    // Token never leaks into summary/list/debug output.
    let summary_json = serde_json::to_string(&summary).unwrap();
    assert!(!summary_json.contains(env["token"].as_str().unwrap()));
    assert!(!summary_json.contains(env["messageToken"].as_str().unwrap()));

    // Capability snapshot exposes parsed skill and MCP metadata without
    // serializing tokens into anything UI-facing.
    let caps = manager.worker_capabilities(1);
    assert_eq!(caps.len(), 1);
    assert_eq!(caps[0].skills.len(), 1);
    assert_eq!(caps[0].skills[0].name, "demo-skill");
    assert_eq!(caps[0].skills[0].skill_uri, "app://release:web/demo-skill");
    assert_eq!(caps[0].mcp.len(), 1);
    assert_eq!(caps[0].mcp[0].name, "tools");
    assert_eq!(caps[0].mcp[0].env["CUSTOM"], "1");
    assert_eq!(caps[0].mcp[0].env["XGRASS_APP_ID"], "web");
    assert!(caps[0].mcp[0].env["XGRASS_APP_TOKEN"].len() > 10);
    assert!(!format!("{:?}", caps[0].mcp[0]).contains(&caps[0].mcp[0].env["XGRASS_APP_TOKEN"]));

    // Gateway port file written.
    let gateway_port = manager.gateway_port().unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("home/apps/.gateway-port"))
            .unwrap()
            .trim(),
        gateway_port.to_string()
    );

    // Stop kills the service process tree and leaves the app restartable.
    let stopped = manager.stop(&key).await.unwrap();
    assert_eq!(stopped.status, AppStatus::Stopped);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(!process_alive(pid).await);

    // Restart, then shutdown cleans both the service and the gateway port file.
    manager.start(&key).await.unwrap();
    let new_pid: u32 = std::fs::read_to_string(root.join("home/apps/web/data/pid.txt"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    manager.shutdown().await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(!process_alive(new_pid).await);
    assert!(!root.join("home/apps/.gateway-port").exists());
    assert!(manager.gateway_port().is_none());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn runtime_init_runs_once_and_wait_timeout_rolls_back() {
    if !node_available() {
        eprintln!("skipping runtime test: node is not available");
        return;
    }
    let root = temp_root("init");
    let manager = std::sync::Arc::new(manager_for(&root));
    let port = free_port();
    let source = root.join("init-app");
    write_source(
        &source,
        &manifest(
            "initapp",
            "release",
            json!({
                "scripts": { "init": "init.js" },
                "services": [{
                    "id": "server",
                    "runtime": "node",
                    "script": "server.js",
                    "args": [port.to_string()],
                    "port": port,
                    "waitFor": { "type": "tcp", "timeoutMs": 5000 }
                }]
            }),
        ),
        &[
            ("ui/index.html", "ok"),
            (
                "init.js",
                "const fs=require('fs');const path=require('path');const p=path.join(process.env.XGRASS_APP_DATA,'init.txt');let n=0;try{n=Number(fs.readFileSync(p,'utf8'))||0}catch{}fs.writeFileSync(p,String(n+1));",
            ),
            ("server.js", HTTP_SERVER_JS),
        ],
    );
    manager
        .install(&source, AppChannel::Release, None)
        .await
        .unwrap();
    let key = AppKey::release("initapp");
    manager.start(&key).await.unwrap();
    let marker = root.join("home/apps/initapp/data/.initialized");
    assert!(marker.is_file());
    assert_eq!(
        std::fs::read_to_string(root.join("home/apps/initapp/data/init.txt")).unwrap(),
        "1"
    );
    manager.stop(&key).await.unwrap();
    manager.start(&key).await.unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("home/apps/initapp/data/init.txt")).unwrap(),
        "1",
        "init must not rerun after .initialized exists"
    );
    manager.stop(&key).await.unwrap();

    // A service that never becomes ready times out, records diagnostics and
    // kills already-started services.
    let hang_port = free_port();
    let hang_source = root.join("hang");
    write_source(
        &hang_source,
        &manifest(
            "hang",
            "release",
            json!({
                "services": [
                    {
                        "id": "started",
                        "runtime": "node",
                        "script": "server.js",
                        "args": [free_port().to_string()],
                        "port": free_port()
                    },
                    {
                        "id": "never",
                        "runtime": "node",
                        "script": "hang.js",
                        "port": hang_port,
                        "dependsOn": ["started"],
                        "waitFor": { "type": "tcp", "timeoutMs": 300 }
                    }
                ]
            }),
        ),
        &[
            ("ui/index.html", "ok"),
            ("server.js", "const fs=require('fs');const path=require('path');fs.writeFileSync(path.join(process.env.XGRASS_APP_DATA,'started-pid.txt'),String(process.pid));setInterval(()=>{},1000);"),
            (
                "hang.js",
                "const fs=require('fs');const path=require('path');fs.writeFileSync(path.join(process.env.XGRASS_APP_DATA,'hang-pid.txt'),String(process.pid));setInterval(()=>{},1000);",
            ),
        ],
    );
    // Fix conflicting port in manifest: the first service got two different
    // ports in its args/port; rebuild cleanly.
    let started_port = free_port();
    write_source(
        &hang_source,
        &manifest(
            "hang",
            "release",
            json!({
                "services": [
                    {
                        "id": "started",
                        "runtime": "node",
                        "script": "server.js",
                        "args": [started_port.to_string()],
                        "port": started_port
                    },
                    {
                        "id": "never",
                        "runtime": "node",
                        "script": "hang.js",
                        "port": hang_port,
                        "dependsOn": ["started"],
                        "waitFor": { "type": "tcp", "timeoutMs": 300 }
                    }
                ]
            }),
        ),
        &[
            ("ui/index.html", "ok"),
            ("server.js", "const fs=require('fs');const path=require('path');fs.writeFileSync(path.join(process.env.XGRASS_APP_DATA,'started-pid.txt'),String(process.pid));require('http').createServer((q,r)=>r.end('ok')).listen(Number(process.argv[2]),'127.0.0.1');"),
            (
                "hang.js",
                "const fs=require('fs');const path=require('path');fs.writeFileSync(path.join(process.env.XGRASS_APP_DATA,'hang-pid.txt'),String(process.pid));setInterval(()=>{},1000);",
            ),
        ],
    );
    manager
        .install(&hang_source, AppChannel::Release, None)
        .await
        .unwrap();
    let error = manager.start(&AppKey::release("hang")).await.unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::WAIT_TIMEOUT);
    assert!(error.message.contains("never"));
    let failed = manager.get(&AppKey::release("hang")).unwrap();
    assert_eq!(failed.status, AppStatus::Error);
    assert!(failed.error.unwrap().contains("never"));
    tokio::time::sleep(Duration::from_millis(200)).await;
    for name in ["started-pid.txt", "hang-pid.txt"] {
        let pid_path = root.join("home/apps/hang/data").join(name);
        if let Ok(text) = std::fs::read_to_string(&pid_path) {
            let pid: u32 = text.trim().parse().unwrap();
            assert!(!process_alive(pid).await, "{name} was left running");
        }
    }
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn workdir_change_rescans_and_stops_old_dev_apps() {
    let root = temp_root("workdir");
    std::fs::create_dir_all(root.join("work/tasks/1/apps")).unwrap();
    std::fs::create_dir_all(root.join("work2/tasks")).unwrap();
    write_source(
        &root.join("work/tasks/1/apps/devapp"),
        &manifest("devapp", "dev", json!({})),
        &[("ui/index.html", "dev")],
    );
    let manager = manager_for(&root);
    assert!(manager.get(&AppKey::dev(1, "devapp")).is_ok());
    // Starting an app with no services marks it running.
    manager.start(&AppKey::dev(1, "devapp")).await.unwrap();
    // Re-applying the same workdir (settings rebuild) must keep dev apps running.
    manager.set_workdir(&root.join("work")).await.unwrap();
    assert_eq!(
        manager.get(&AppKey::dev(1, "devapp")).unwrap().status,
        AppStatus::Running
    );
    manager.set_workdir(&root.join("work2")).await.unwrap();
    assert!(manager.get(&AppKey::dev(1, "devapp")).is_err());
    assert!(manager.worker_capabilities(1).is_empty());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn runtime_starts_python_service_when_interpreter_is_present() {
    if !python_available() {
        eprintln!("skipping python runtime test: python is not available");
        return;
    }
    let root = temp_root("python-runtime");
    let python = if cfg!(windows) {
        PathBuf::from("python")
    } else {
        PathBuf::from("python3")
    };
    let manager = AppManager::new(
        AppConfig::new(root.join("home/apps"), root.join("work"))
            .with_interpreters(Some(python), None),
    )
    .unwrap();
    let port = free_port();
    let source = root.join("src");
    write_source(
        &source,
        &manifest(
            "pyweb",
            "release",
            json!({
                "services": [{
                    "id": "server",
                    "runtime": "python",
                    "script": "server.py",
                    "args": [port.to_string()],
                    "port": port,
                    "waitFor": { "type": "http", "path": "/", "timeoutMs": 8000 }
                }]
            }),
        ),
        &[
            ("ui/index.html", "<h1>py</h1>"),
            ("server.py", HTTP_SERVER_PY),
        ],
    );
    manager
        .install(&source, AppChannel::Release, None)
        .await
        .unwrap();
    let key = AppKey::release("pyweb");
    let summary = manager.start(&key).await.unwrap();
    assert_eq!(summary.status, AppStatus::Running);
    let env: Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("home/apps/pyweb/data/env.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(env["runtime"], "python");
    assert_eq!(env["id"], "pyweb");
    assert_eq!(env["channel"], "release");
    let body = reqwest::get(format!("http://127.0.0.1:{port}/"))
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(body, "healthy");
    manager.stop(&key).await.unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(reqwest::get(format!("http://127.0.0.1:{port}/"))
        .await
        .is_err());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn ordinary_installs_never_receive_host_capabilities_and_runtime_trust_is_enforced() {
    let root = temp_root("host-trust");
    let manager = manager_for(&root);
    for host in [
        json!({ "pty": true }),
        json!({ "browser": true }),
        json!({ "library": true }),
        json!({ "tasks": true }),
        json!({ "schedule": true }),
    ] {
        let source = root.join(format!("host-{}", uuid::Uuid::new_v4().simple()));
        write_source(
            &source,
            &manifest("hostapp", "release", json!({ "host": host, "mcp": [] })),
            &[("ui/index.html", "host")],
        );
        let error = manager
            .install(&source, AppChannel::Release, None)
            .await
            .unwrap_err();
        assert_eq!(error.code, xgrass_app::codes::INVALID_MANIFEST, "{host}");
        assert!(
            error.message.contains("reserved for built-in apps"),
            "{}",
            error.message
        );
        let dev_source = root.join(format!("dev-host-{}", uuid::Uuid::new_v4().simple()));
        write_source(
            &dev_source,
            &manifest("hostapp", "dev", json!({ "host": host, "mcp": [] })),
            &[("ui/index.html", "host")],
        );
        let error = manager
            .install(&dev_source, AppChannel::Dev, Some(TaskContext::new(3)))
            .await
            .unwrap_err();
        assert_eq!(error.code, xgrass_app::codes::INVALID_MANIFEST, "{host}");
    }
    // ZIP import with host flags is rejected too.
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("app/app.json", options).unwrap();
        zip.write_all(
            serde_json::to_string(&manifest(
                "ziphost",
                "release",
                json!({ "host": { "browser": true } }),
            ))
            .unwrap()
            .as_bytes(),
        )
        .unwrap();
        zip.start_file("app/ui/index.html", options).unwrap();
        zip.write_all(b"<h1>host</h1>").unwrap();
        zip.finish().unwrap();
    }
    let error = manager
        .import_zip(cursor.get_ref(), None)
        .await
        .unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::INVALID_MANIFEST);

    // A bundled built-in host app starts; a fabricated .builtin directory for
    // an id that is not in the bundled list is rejected at runtime.
    let builtin_dir = root.join("builtin");
    write_source(
        &builtin_dir.join("fakebrowser"),
        &manifest(
            "fakebrowser",
            "release",
            json!({
                "host": { "browser": true },
                "mcp": [{ "name": "browser", "command": "host", "args": [] }]
            }),
        ),
        &[("ui/index.html", "fake browser")],
    );
    let trusted = AppManager::start_with_gateway(
        AppConfig::new(root.join("trusted-apps"), root.join("work"))
            .with_builtin_apps(builtin_dir.clone()),
    )
    .await
    .unwrap();
    let key = AppKey::release("fakebrowser");
    let started = trusted.start(&key).await.unwrap();
    assert_eq!(started.status, AppStatus::Running);
    let record = trusted.open_record(&key).unwrap();
    assert!(
        record.url.contains("#browserAccess="),
        "built-in host app URL must carry its per-run browserAccess fragment: {}",
        record.url
    );
    trusted.shutdown().await;

    // Fabricated marker in a normal release tree: not in bundled list.
    let rogue = root.join("trusted-apps").join("evilhost");
    std::fs::create_dir_all(rogue.join("app").join("ui")).unwrap();
    std::fs::write(
        rogue.join("app").join("app.json"),
        serde_json::to_string(&manifest(
            "evilhost",
            "release",
            json!({ "host": { "browser": true } }),
        ))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(rogue.join("app").join("ui").join("index.html"), "evil").unwrap();
    std::fs::write(rogue.join(".builtin"), b"builtin\nevilhost\n").unwrap();
    trusted.rescan().unwrap();
    let error = trusted
        .start(&AppKey::release("evilhost"))
        .await
        .unwrap_err();
    assert_eq!(
        error.code,
        xgrass_app::codes::INVALID_MANIFEST,
        "{}",
        error.message
    );
    assert!(trusted.open_record(&AppKey::release("evilhost")).is_err());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn builtin_tasks_seeds_autostarts_protects_tokens_and_rejects_forged_id_claims() {
    let root = temp_root("builtin-tasks");
    let release_root = root.join("home/apps");
    let workdir = root.join("work");
    let builtin = root.join("builtin");
    let tasks_manifest = json!({
        "id": "tasks",
        "name": "Tasks",
        "version": "0.1.0",
        "description": "read-only built-in tasks",
        "channel": "release",
        "category": "system",
        "multiInstance": false,
        "ui": { "type": "static", "entry": "ui/index.html" },
        "host": { "tasks": true },
        "mcp": [{ "name": "tasks", "command": "host", "args": [] }]
    });
    write_source(
        &builtin.join("tasks"),
        &tasks_manifest,
        &[("ui/index.html", "<h1>tasks</h1>")],
    );
    let manager = AppManager::start_with_gateway(
        AppConfig::new(&release_root, &workdir).with_builtin_apps(&builtin),
    )
    .await
    .unwrap();
    let key = AppKey::release("tasks");
    let summary = manager.get(&key).unwrap();
    assert!(summary.builtin);
    assert!(!summary.multi_instance);
    assert_eq!(summary.category.as_deref(), Some("system"));
    assert!(release_root.join("tasks/.builtin").is_file());
    assert!(release_root.join("tasks/data").is_dir());
    // Autostart with Browser disabled still starts Tasks.
    let failures = manager.autostart_builtins(false).await;
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(manager.get(&key).unwrap().status, AppStatus::Running);
    let record = manager.open_record(&key).unwrap();
    assert!(record.url.contains("#tasksAccess="), "{}", record.url);
    assert!(
        !record.url.contains('?'),
        "tasks access token must stay in the fragment: {}",
        record.url
    );
    let first_token = record
        .url
        .split("#tasksAccess=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .to_string();
    // Token rotates on restart and never appears in summary/list.
    manager.stop(&key).await.unwrap();
    manager.start(&key).await.unwrap();
    let second_token = manager
        .open_record(&key)
        .unwrap()
        .url
        .split("#tasksAccess=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .to_string();
    assert_ne!(first_token, second_token);
    assert!(!serde_json::to_string(&manager.list())
        .unwrap()
        .contains(&second_token));

    // Built-in protection: no uninstall, export, replace or zip replace.
    assert_eq!(
        manager.uninstall(&key, true).await.unwrap_err().code,
        xgrass_app::codes::BUILTIN_APP
    );
    assert_eq!(
        manager.export_bytes(&key).unwrap_err().code,
        xgrass_app::codes::BUILTIN_APP
    );
    let replacement = root.join("replacement");
    let mut replaced_manifest = manifest("tasks", "release", json!({}));
    replaced_manifest["version"] = json!("9.9.9");
    write_source(&replacement, &replaced_manifest, &[("ui/index.html", "x")]);
    assert_eq!(
        manager
            .install_with_options(&replacement, AppChannel::Release, None, true)
            .await
            .unwrap_err()
            .code,
        xgrass_app::codes::BUILTIN_APP
    );
    manager.shutdown().await;
    drop(manager);

    // Pre-existing non-builtin app with the same id is not overwritten and
    // does not gain host.tasks trust from the string id.
    let conflict_root = temp_root("builtin-tasks-conflict");
    let conflict_release = conflict_root.join("home/apps");
    let plain_tasks = manifest("tasks", "release", json!({}));
    write_source(
        &conflict_release.join("tasks"),
        &plain_tasks,
        &[("ui/index.html", "custom-tasks")],
    );
    let conflict = AppManager::new(
        AppConfig::new(&conflict_release, conflict_root.join("work")).with_builtin_apps(&builtin),
    )
    .unwrap();
    let summary = conflict.get(&key).unwrap();
    assert!(!summary.builtin);
    assert_eq!(
        std::fs::read_to_string(conflict_release.join("tasks/app/ui/index.html")).unwrap(),
        "custom-tasks"
    );
    assert!(conflict
        .diagnostics()
        .iter()
        .any(|diag| diag.message.contains("not marked .builtin")));
    drop(conflict);

    // A forged .builtin marker for id "tasks" is rejected at runtime when the
    // bundled trusted list does not contain it.
    let forged_root = temp_root("builtin-tasks-forged");
    let forged_release = forged_root.join("home/apps");
    write_source(
        &forged_release.join("tasks"),
        &tasks_manifest,
        &[("ui/index.html", "forged")],
    );
    std::fs::write(forged_release.join("tasks/.builtin"), b"builtin\ntasks\n").unwrap();
    let forged =
        AppManager::new(AppConfig::new(&forged_release, forged_root.join("work"))).unwrap();
    let error = forged.start(&key).await.unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::INVALID_MANIFEST);
    assert!(
        error.message.contains("trusted") || error.message.contains("bundled"),
        "{}",
        error.message
    );
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(conflict_root);
    let _ = std::fs::remove_dir_all(forged_root);
}

#[tokio::test]
async fn builtin_schedule_seeds_autostarts_protects_tokens_and_rejects_forged_id_claims() {
    let root = temp_root("builtin-schedule");
    let release_root = root.join("home/apps");
    let workdir = root.join("work");
    let builtin = root.join("builtin");
    let schedule_manifest = json!({
        "id": "schedule",
        "name": "Schedules",
        "version": "0.1.0",
        "description": "built-in schedule manager",
        "channel": "release",
        "category": "system",
        "multiInstance": false,
        "ui": { "type": "static", "entry": "ui/index.html" },
        "host": { "schedule": true },
        "mcp": [{ "name": "schedule", "command": "host", "args": [] }]
    });
    write_source(
        &builtin.join("schedule"),
        &schedule_manifest,
        &[("ui/index.html", "<h1>schedule</h1>")],
    );
    let manager = AppManager::start_with_gateway(
        AppConfig::new(&release_root, &workdir).with_builtin_apps(&builtin),
    )
    .await
    .unwrap();
    let key = AppKey::release("schedule");
    let summary = manager.get(&key).unwrap();
    assert!(summary.builtin);
    assert!(!summary.multi_instance);
    assert_eq!(summary.category.as_deref(), Some("system"));
    assert!(release_root.join("schedule/.builtin").is_file());
    assert!(release_root.join("schedule/data").is_dir());
    let failures = manager.autostart_builtins(false).await;
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(manager.get(&key).unwrap().status, AppStatus::Running);
    let record = manager.open_record(&key).unwrap();
    assert!(record.url.contains("#scheduleAccess="), "{}", record.url);
    assert!(!record.url.contains('?'), "{}", record.url);
    let first_token = record
        .url
        .split("#scheduleAccess=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .to_string();
    manager.stop(&key).await.unwrap();
    manager.start(&key).await.unwrap();
    let second_token = manager
        .open_record(&key)
        .unwrap()
        .url
        .split("#scheduleAccess=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .to_string();
    assert_ne!(first_token, second_token);
    assert!(!serde_json::to_string(&manager.list())
        .unwrap()
        .contains(&second_token));
    assert_eq!(
        manager.uninstall(&key, true).await.unwrap_err().code,
        xgrass_app::codes::BUILTIN_APP
    );
    assert_eq!(
        manager.export_bytes(&key).unwrap_err().code,
        xgrass_app::codes::BUILTIN_APP
    );
    manager.shutdown().await;
    drop(manager);

    // A forged .builtin marker for id "schedule" is rejected when the bundled
    // trusted list does not contain it.
    let forged_root = temp_root("builtin-schedule-forged");
    let forged_release = forged_root.join("home/apps");
    write_source(
        &forged_release.join("schedule"),
        &schedule_manifest,
        &[("ui/index.html", "forged")],
    );
    std::fs::write(
        forged_release.join("schedule/.builtin"),
        b"builtin\nschedule\n",
    )
    .unwrap();
    let forged =
        AppManager::new(AppConfig::new(&forged_release, forged_root.join("work"))).unwrap();
    let error = forged.start(&key).await.unwrap_err();
    assert_eq!(error.code, xgrass_app::codes::INVALID_MANIFEST);
    assert!(
        error.message.contains("trusted") || error.message.contains("bundled"),
        "{}",
        error.message
    );
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(forged_root);
}

#[tokio::test]
async fn protocol_fixture_dynamic_port_http_mcp_host_api_and_revocation() {
    if !node_available() {
        eprintln!("skipping protocol fixture test: node is not available");
        return;
    }
    let root = temp_root("protocol");
    let manager = std::sync::Arc::new(manager_for(&root));
    let gateway = manager.start_gateway().await.unwrap();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/protocol-app");
    manager
        .install(&source, AppChannel::Dev, Some(TaskContext::new(7)))
        .await
        .unwrap();
    let key = AppKey::dev(7, "protocol_fixture");
    manager.start(&key).await.unwrap();
    let port1 = manager.service_port(&key, "main").expect("allocated port");
    assert_ne!(port1, 0);
    let generation1 = manager.run_generation(&key).expect("generation");

    let http = reqwest::Client::new();
    let gateway_base = format!("http://127.0.0.1:{gateway}");

    // Static UI stays on the gateway and the service is reachable same-origin.
    let health_response = http
        .get(format!(
            "{gateway_base}/service/dev/7/protocol_fixture/main/health"
        ))
        .send()
        .await
        .unwrap();
    let health_status = health_response.status();
    let health_text = health_response.text().await.unwrap();
    assert_eq!(health_status, reqwest::StatusCode::OK, "{health_text}");
    let health: Value = serde_json::from_str(&health_text).unwrap();
    assert_eq!(health["ok"], true, "{health_text}");
    assert_eq!(health["port"], json!(port1), "{health_text}");
    let ui = http
        .get(format!("{gateway_base}/apps/dev/7/protocol_fixture/ui"))
        .send()
        .await
        .unwrap();
    assert_eq!(ui.status(), reqwest::StatusCode::OK);

    // The declared MCP path is never exposed through the UI service proxy.
    for blocked in [
        format!("{gateway_base}/service/dev/7/protocol_fixture/main/mcp"),
        format!("{gateway_base}/apps/dev/7/protocol_fixture/service/mcp"),
    ] {
        let response = http.get(&blocked).send().await.unwrap();
        assert_eq!(
            response.status(),
            reqwest::StatusCode::NOT_FOUND,
            "{blocked}"
        );
    }

    // Running app capabilities carry an HTTP MCP endpoint and task-bound token.
    let caps = manager.worker_capabilities(7);
    let fixture = caps
        .iter()
        .find(|cap| cap.key == key)
        .expect("app capability");
    let mcp = fixture
        .mcp
        .iter()
        .find(|server| server.name == "fixture")
        .expect("http mcp capability");
    let http_mcp = mcp.http.as_ref().expect("http mcp metadata");
    assert_eq!(http_mcp.service, "main");
    assert_eq!(http_mcp.path, "/mcp");
    assert!(http_mcp.url.starts_with(&format!(
        "{gateway_base}/internal/mcp/v1/dev/7/protocol_fixture/"
    )));
    let token = http_mcp.token.clone();
    let mcp_url = http_mcp.url.clone();
    assert!(!format!("{mcp:?}").contains(&token));

    // A later capability snapshot (task preview, settings meta) must not
    // rotate the token out from under a worker still holding the first one.
    let caps_again = manager.worker_capabilities(7);
    let token_again = caps_again
        .iter()
        .find(|cap| cap.key == key)
        .expect("app capability")
        .mcp
        .iter()
        .find(|server| server.name == "fixture")
        .expect("http mcp capability")
        .http
        .as_ref()
        .expect("http mcp metadata")
        .token
        .clone();
    assert_eq!(token, token_again);

    async fn rpc(url: &str, token: Option<&str>, body: Value) -> reqwest::Response {
        let client = reqwest::Client::new();
        let mut request = client
            .post(url)
            .header("accept", "application/json, text/event-stream")
            .header("content-type", "application/json")
            .json(&body);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        request.send().await.unwrap()
    }

    let init = rpc(
        &mcp_url,
        Some(&token),
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
    )
    .await;
    assert_eq!(init.status(), reqwest::StatusCode::OK);
    let init: Value = init.json().await.unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "fixture");

    let listed: Value = rpc(
        &mcp_url,
        Some(&token),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }),
    )
    .await
    .json()
    .await
    .unwrap();
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert_eq!(names, vec!["echo", "count"]);

    // Tool execution shares the single service process state.
    let echoed: Value = rpc(
        &mcp_url,
        Some(&token),
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": { "name": "echo", "arguments": { "text": "hi" } }
        }),
    )
    .await
    .json()
    .await
    .unwrap();
    assert!(echoed["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .starts_with("echo:hi:1"));
    let state: Value = http
        .get(format!(
            "{gateway_base}/service/dev/7/protocol_fixture/main/state"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(state["calls"], 1);
    assert_eq!(state["port"], json!(port1));

    // Missing and forged tokens are rejected.
    let missing = rpc(
        &mcp_url,
        None,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .await;
    assert_eq!(missing.status(), reqwest::StatusCode::UNAUTHORIZED);
    let forged = rpc(
        &mcp_url,
        Some("xgm_forged"),
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .await;
    assert_eq!(forged.status(), reqwest::StatusCode::UNAUTHORIZED);
    // A token for a different server is rejected.
    let other = http
        .post(format!(
            "{gateway_base}/internal/mcp/v1/dev/7/protocol_fixture/other"
        ))
        .bearer_auth(&token)
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .send()
        .await
        .unwrap();
    assert_eq!(other.status(), reqwest::StatusCode::NOT_FOUND);

    // Host API: declared capability works through the service token; an
    // undeclared capability is rejected. The identity reports the generation.
    let probe: Value = http
        .get(format!(
            "{gateway_base}/service/dev/7/protocol_fixture/main/host-probe?cap=identity.read"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(probe["upstreamStatus"], 200, "{probe}");
    assert_eq!(probe["body"]["app"]["id"], "protocol_fixture");
    assert_eq!(probe["body"]["generation"], json!(generation1));
    let denied: Value = http
        .get(format!(
            "{gateway_base}/service/dev/7/protocol_fixture/main/host-probe?cap=not.declared"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(denied["upstreamStatus"], 401, "{denied}");
    let no_token = http
        .get(format!("{gateway_base}/internal/host-api/v1/identity.read"))
        .send()
        .await
        .unwrap();
    assert_eq!(no_token.status(), reqwest::StatusCode::UNAUTHORIZED);

    // messages.deliver goes through the inbox; the request body is validated.
    let delivered: Value = http
        .get(format!(
            "{gateway_base}/service/dev/7/protocol_fixture/main/host-probe?cap=messages.deliver&method=POST&text=hello"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(delivered["upstreamStatus"], 200, "{delivered}");
    assert_eq!(delivered["body"]["text"], "hello");
    assert_eq!(manager.drain_inbox().len(), 1);

    // Durable host outbox: events enqueued while running (or stopped) are
    // delivered after the cursor and acknowledged idempotently.
    let seq = manager
        .enqueue_host_event(&key, "archive.requested", json!({ "doc": "a" }))
        .unwrap();
    assert!(seq >= 1);
    let polled: Value = http
        .get(format!(
            "{gateway_base}/service/dev/7/protocol_fixture/main/host-probe?cap=events.poll&after=0"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(polled["upstreamStatus"], 200, "{polled}");
    let events = polled["body"]["events"].as_array().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["seq"], json!(seq));
    assert_eq!(events[0]["type"], "archive.requested");
    let acked: Value = http
        .get(format!(
            "{gateway_base}/service/dev/7/protocol_fixture/main/host-probe?cap=events.ack&method=POST&cursor={seq}"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(acked["upstreamStatus"], 200, "{acked}");
    assert_eq!(acked["body"]["cursor"], json!(seq));
    // Second ack is idempotent and poll no longer returns acknowledged rows.
    let polled_again: Value = http
        .get(format!(
            "{gateway_base}/service/dev/7/protocol_fixture/main/host-probe?cap=events.poll&after=0"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(polled_again["body"]["events"].as_array().unwrap().len(), 0);

    // Stop revokes MCP tokens, the gateway generation and service credential.
    manager.stop(&key).await.unwrap();
    let after_stop = rpc(
        &mcp_url,
        Some(&token),
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .await;
    assert_eq!(after_stop.status(), reqwest::StatusCode::CONFLICT);
    let stopped_probe: Value = http
        .get(format!(
            "{gateway_base}/service/dev/7/protocol_fixture/main/host-probe?cap=identity.read"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        stopped_probe["error"]["code"], "app_stopped",
        "{stopped_probe}"
    );

    // Restart allocates a fresh port and generation; the old token stays dead.
    manager.start(&key).await.unwrap();
    let port2 = manager.service_port(&key, "main").expect("restarted port");
    let generation2 = manager.run_generation(&key).expect("restarted generation");
    assert_ne!(port1, port2);
    assert!(generation2 > generation1);
    let stale = rpc(
        &mcp_url,
        Some(&token),
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .await;
    assert_eq!(stale.status(), reqwest::StatusCode::UNAUTHORIZED);

    let caps2 = manager.worker_capabilities(7);
    let mcp2 = caps2
        .iter()
        .find(|cap| cap.key == key)
        .unwrap()
        .mcp
        .iter()
        .find(|server| server.name == "fixture")
        .unwrap();
    let http_mcp2 = mcp2.http.as_ref().unwrap();
    let listed2: Value = rpc(
        &http_mcp2.url,
        Some(&http_mcp2.token),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    )
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(listed2["result"]["tools"].as_array().unwrap().len(), 2);
    let state2: Value = http
        .get(format!(
            "{gateway_base}/service/dev/7/protocol_fixture/main/state"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(state2["calls"], 0, "restart is a fresh process");

    manager.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}
