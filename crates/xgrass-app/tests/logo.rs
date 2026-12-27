//! App logo: manifest `logo` -> validated file -> `AppSummary.logo` revision,
//! install / export / import / built-in seeding carrying `assets/logo.png`,
//! and the diagnostics-instead-of-failure rule.

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use xgrass_app::{codes, AppChannel, AppConfig, AppKey, AppManager, AppStatus, TaskContext};

fn temp_root(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xgrass-logo-it-{}-{}-{}",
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

/// Minimal PNG: signature + IHDR (+ filler so different `fill` bytes hash
/// differently). Only the header is inspected by the host.
fn png(width: u32, height: u32, fill: u8) -> Vec<u8> {
    let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    bytes.extend_from_slice(&[0, 0, 0, 13]);
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
    bytes.extend_from_slice(&[0, 0, 0, 0]);
    bytes.extend_from_slice(&[fill; 48]);
    bytes
}

fn manifest(id: &str, channel: &str, version: &str, extra: Value) -> Value {
    let mut base = json!({
        "id": id,
        "name": format!("App {id}"),
        "version": version,
        "description": "logo test app",
        "icon": "🧪",
        "channel": channel,
        "ui": { "type": "static", "entry": "ui/index.html" }
    });
    for (key, value) in extra.as_object().cloned().unwrap_or_default() {
        base[key] = value;
    }
    base
}

/// Write `{dir}/app/app.json` plus binary files relative to `{dir}/app`.
fn write_app(dir: &Path, manifest: &Value, files: &[(&str, &[u8])]) {
    let app = dir.join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        serde_json::to_string_pretty(manifest).unwrap(),
    )
    .unwrap();
    std::fs::write(app.join("index.html"), b"<h1>x</h1>").ok();
    for (relative, content) in files {
        let path = app.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
}

fn write_ui(dir: &Path) {
    let ui = dir.join("app/ui");
    std::fs::create_dir_all(&ui).unwrap();
    std::fs::write(ui.join("index.html"), b"<h1>ui</h1>").unwrap();
}

fn is_rev(value: &str) -> bool {
    value.len() == 12
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[tokio::test]
async fn summary_logo_is_an_opaque_rev_and_never_leaks_paths() {
    let root = temp_root("summary");
    let source = root.join("src");
    let logo = png(256, 256, 1);
    write_app(
        &source,
        &manifest(
            "brand",
            "release",
            "0.1.0",
            json!({ "logo": "assets/logo.png" }),
        ),
        &[("assets/logo.png", &logo)],
    );
    write_ui(&source);
    write_app(
        &root.join("src2"),
        &manifest("plain", "release", "0.1.0", json!({})),
        &[],
    );
    write_ui(&root.join("src2"));

    let manager = manager_for(&root);
    let with_logo = manager
        .install(&source, AppChannel::Release, None)
        .await
        .unwrap();
    let rev = with_logo.logo.clone().expect("valid logo gives a rev");
    assert!(is_rev(&rev), "{rev}");
    assert_eq!(
        with_logo.icon.as_deref(),
        Some("🧪"),
        "icon stays the fallback"
    );

    let serialized = serde_json::to_value(&with_logo).unwrap();
    assert_eq!(serialized["logo"], json!(rev));
    let text = serialized.to_string();
    assert!(!text.contains("assets/logo.png"), "{text}");
    assert!(!text.contains(root.to_str().unwrap()), "{text}");

    let plain = manager
        .install(&root.join("src2"), AppChannel::Release, None)
        .await
        .unwrap();
    assert!(plain.logo.is_none());
    assert!(serde_json::to_value(&plain).unwrap().get("logo").is_none());
    // Old clients and old payloads without `logo` still deserialize.
    let round: xgrass_app::AppSummary =
        serde_json::from_value(serde_json::to_value(&plain).unwrap()).unwrap();
    assert!(round.logo.is_none());

    let list = manager.list();
    assert!(list.diagnostics.is_empty(), "{:?}", list.diagnostics);
    let by_key = |key: &str| list.apps.iter().find(|app| app.key == key).unwrap();
    assert_eq!(by_key("release:brand").logo.as_deref(), Some(rev.as_str()));
    assert!(by_key("release:plain").logo.is_none());

    let asset = manager.logo(&AppKey::release("brand")).unwrap();
    assert_eq!(asset.rev, rev);
    assert_eq!(asset.bytes, logo);
    let missing = manager.logo(&AppKey::release("plain")).unwrap_err();
    assert_eq!(missing.code, codes::NOT_FOUND);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn invalid_logo_files_become_diagnostics_and_never_block_the_app() {
    let root = temp_root("invalid");
    let release = root.join("home/apps");

    type LogoFiles = Vec<(&'static str, Vec<u8>)>;
    let cases: Vec<(&str, LogoFiles)> = vec![
        ("missing", vec![]),
        (
            "notpng",
            vec![("assets/logo.png", b"GIF89a-not-a-png".to_vec())],
        ),
        ("wide", vec![("assets/logo.png", png(256, 128, 2))]),
        ("tiny", vec![("assets/logo.png", png(64, 64, 2))]),
        (
            "huge",
            vec![("assets/logo.png", {
                let mut bytes = png(256, 256, 2);
                bytes.resize(256 * 1024 + 1, 0);
                bytes
            })],
        ),
    ];
    for (id, files) in &cases {
        let dir = release.join(id);
        let files: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(path, bytes)| (*path, bytes.as_slice()))
            .collect();
        write_app(
            &dir,
            &manifest(id, "release", "0.1.0", json!({ "logo": "assets/logo.png" })),
            &files,
        );
        write_ui(&dir);
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let outside = root.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("real.png"), png(256, 256, 3)).unwrap();

        let linked = release.join("linkfile");
        write_app(
            &linked,
            &manifest(
                "linkfile",
                "release",
                "0.1.0",
                json!({ "logo": "assets/logo.png" }),
            ),
            &[],
        );
        write_ui(&linked);
        std::fs::create_dir_all(linked.join("app/assets")).unwrap();
        symlink(outside.join("real.png"), linked.join("app/assets/logo.png")).unwrap();

        let escaped = release.join("linkdir");
        write_app(
            &escaped,
            &manifest(
                "linkdir",
                "release",
                "0.1.0",
                json!({ "logo": "gfx/real.png" }),
            ),
            &[],
        );
        write_ui(&escaped);
        symlink(&outside, escaped.join("app/gfx")).unwrap();
    }

    let manager = manager_for(&root);
    let list = manager.list();
    let mut ids: Vec<&str> = cases.iter().map(|(id, _)| *id).collect();
    if cfg!(unix) {
        ids.extend(["linkfile", "linkdir"]);
    }
    for id in ids {
        let key = format!("release:{id}");
        let app = list
            .apps
            .iter()
            .find(|app| app.key == key)
            .unwrap_or_else(|| panic!("{key} must still be listed"));
        assert!(app.logo.is_none(), "{key}");
        assert_eq!(app.status, AppStatus::Stopped, "{key}");
        assert_eq!(app.icon.as_deref(), Some("🧪"));
        let diagnostics: Vec<_> = list
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.key.as_deref() == Some(key.as_str()))
            .collect();
        assert_eq!(diagnostics.len(), 1, "{key}: {:?}", list.diagnostics);
        let message = &diagnostics[0].message;
        assert!(message.starts_with("logo ignored: "), "{key}: {message}");
        assert!(message.contains("keeps its icon"), "{key}: {message}");
        assert!(
            !message.contains(root.to_str().unwrap()),
            "{key}: {message}"
        );
        assert!(!diagnostics[0].path.contains(root.to_str().unwrap()));
        assert_eq!(
            manager.logo(&AppKey::release(id)).unwrap_err().code,
            codes::NOT_FOUND
        );
    }
    let reason = |key: &str| {
        list.diagnostics
            .iter()
            .find(|diagnostic| diagnostic.key.as_deref() == Some(key))
            .unwrap()
            .message
            .clone()
    };
    assert!(reason("release:missing").contains("not found"));
    assert!(reason("release:notpng").contains("not a PNG"));
    assert!(reason("release:wide").contains("square"));
    assert!(reason("release:tiny").contains("128-1024"));
    assert!(reason("release:huge").contains("256 KiB"));
    #[cfg(unix)]
    {
        assert!(reason("release:linkfile").contains("symbolic"));
        assert!(reason("release:linkdir").contains("symbolic"));
    }

    // Installing an app whose logo is invalid succeeds too (not a rollback).
    let source = root.join("src");
    write_app(
        &source,
        &manifest(
            "installbad",
            "release",
            "0.1.0",
            json!({ "logo": "assets/logo.png" }),
        ),
        &[("assets/logo.png", &png(300, 200, 4))],
    );
    write_ui(&source);
    let summary = manager
        .install(&source, AppChannel::Release, None)
        .await
        .expect("invalid logo must not fail install");
    assert!(summary.logo.is_none());
    assert_eq!(summary.status, AppStatus::Stopped);
    assert!(manager
        .list()
        .diagnostics
        .iter()
        .any(|d| d.key.as_deref() == Some("release:installbad")));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn logo_lookup_rereads_disk_validates_keys_and_supports_dev_apps() {
    let root = temp_root("lookup");
    let manager = manager_for(&root);
    let source = root.join("src");
    write_app(
        &source,
        &manifest(
            "live",
            "release",
            "0.1.0",
            json!({ "logo": "assets/logo.png" }),
        ),
        &[("assets/logo.png", &png(256, 256, 1))],
    );
    write_ui(&source);
    let first = manager
        .install(&source, AppChannel::Release, None)
        .await
        .unwrap()
        .logo
        .unwrap();

    // Replace the file on disk: the endpoint-facing lookup is fresh, the
    // summary rev follows after a rescan.
    let installed = root.join("home/apps/live/app/assets/logo.png");
    std::fs::write(&installed, png(256, 256, 9)).unwrap();
    let key = AppKey::release("live");
    let fresh = manager.logo(&key).unwrap().rev;
    assert!(is_rev(&fresh));
    assert_ne!(fresh, first);
    assert_eq!(
        manager.get(&key).unwrap().logo.as_deref(),
        Some(first.as_str())
    );
    manager.rescan().unwrap();
    assert_eq!(
        manager.get(&key).unwrap().logo.as_deref(),
        Some(fresh.as_str())
    );

    // Break it on disk: lookup turns into not_found without a path.
    std::fs::write(&installed, b"broken").unwrap();
    let error = manager.logo(&key).unwrap_err();
    assert_eq!(error.code, codes::NOT_FOUND);
    assert!(!error.message.contains(root.to_str().unwrap()));

    // Malformed ids are invalid arguments, unknown apps are not found.
    assert_eq!(
        manager.logo(&AppKey::release("Bad_ID")).unwrap_err().code,
        codes::INVALID_ARGUMENTS
    );
    assert_eq!(
        manager.logo(&AppKey::release("../x")).unwrap_err().code,
        codes::INVALID_ARGUMENTS
    );
    assert_eq!(
        manager.logo(&AppKey::release("ghost")).unwrap_err().code,
        codes::NOT_FOUND
    );
    assert_eq!(
        manager.logo(&AppKey::dev(5, "ghost")).unwrap_err().code,
        codes::NOT_FOUND
    );

    // Dev (third-party) apps may ship a logo as well.
    let dev_source = root.join("dev-src");
    write_app(
        &dev_source,
        &manifest(
            "devlogo",
            "dev",
            "0.1.0",
            json!({ "logo": "assets/logo.png" }),
        ),
        &[("assets/logo.png", &png(512, 512, 5))],
    );
    write_ui(&dev_source);
    let summary = manager
        .install(&dev_source, AppChannel::Dev, Some(TaskContext::new(3)))
        .await
        .unwrap();
    assert_eq!(summary.key, "dev:3:devlogo");
    assert!(is_rev(summary.logo.as_deref().unwrap()));
    assert_eq!(
        manager.logo(&AppKey::dev(3, "devlogo")).unwrap().rev,
        summary.logo.unwrap()
    );
    // The same id in another task is a different app.
    assert_eq!(
        manager.logo(&AppKey::dev(4, "devlogo")).unwrap_err().code,
        codes::NOT_FOUND
    );
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn zip_export_packs_assets_logo_and_import_restores_the_same_rev() {
    let root = temp_root("zip");
    let manager = manager_for(&root);
    let source = root.join("src");
    let logo = png(256, 256, 7);
    write_app(
        &source,
        &manifest(
            "zipped",
            "release",
            "0.1.0",
            json!({ "logo": "assets/logo.png" }),
        ),
        &[("assets/logo.png", &logo)],
    );
    write_ui(&source);
    let rev = manager
        .install(&source, AppChannel::Release, None)
        .await
        .unwrap()
        .logo
        .unwrap();

    let key = AppKey::release("zipped");
    let (_, bytes) = manager.export_bytes(&key).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes.clone())).unwrap();
    let mut names = Vec::new();
    for index in 0..archive.len() {
        names.push(archive.by_index(index).unwrap().name().unwrap().to_string());
    }
    assert!(
        names.contains(&"app/assets/logo.png".to_string()),
        "export must carry the logo with app/: {names:?}"
    );
    let mut packed = Vec::new();
    archive
        .by_name("app/assets/logo.png")
        .unwrap()
        .read_to_end(&mut packed)
        .unwrap();
    assert_eq!(packed, logo);
    assert!(names.iter().all(|name| !name.contains("data")));

    manager.uninstall(&key, false).await.unwrap();
    assert!(manager
        .list()
        .apps
        .iter()
        .all(|app| app.key != "release:zipped"));
    let imported = manager.import_zip(&bytes, None).await.unwrap();
    assert_eq!(imported.logo.as_deref(), Some(rev.as_str()));
    assert_eq!(manager.logo(&key).unwrap().bytes, logo);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn builtin_seed_copies_the_assets_directory_and_upgrades_the_logo() {
    let root = temp_root("builtin");
    let release_root = root.join("home/apps");
    let workdir = root.join("work");
    let bundled = root.join("bundled");
    let v1_logo = png(256, 256, 1);
    let extra = json!({ "logo": "assets/logo.png" });
    write_app(
        &bundled.join("brand"),
        &manifest("brand", "release", "0.1.0", extra.clone()),
        &[
            ("assets/logo.png", &v1_logo),
            ("assets/nested/readme.txt", b"keep nested files"),
        ],
    );
    write_ui(&bundled.join("brand"));
    let config = AppConfig::new(&release_root, &workdir).with_builtin_apps(&bundled);
    let manager = AppManager::new(config.clone()).unwrap();
    let key = AppKey::release("brand");
    let summary = manager.get(&key).unwrap();
    assert!(summary.builtin);
    let rev_v1 = summary
        .logo
        .clone()
        .expect("seeded built-in app has a logo");
    assert_eq!(
        std::fs::read(release_root.join("brand/app/assets/logo.png")).unwrap(),
        v1_logo
    );
    assert_eq!(
        std::fs::read(release_root.join("brand/app/assets/nested/readme.txt")).unwrap(),
        b"keep nested files"
    );
    assert_eq!(manager.logo(&key).unwrap().rev, rev_v1);
    assert!(manager.list().diagnostics.is_empty());
    std::fs::write(release_root.join("brand/data/user.txt"), "keep me").unwrap();
    drop(manager);

    // A newer bundled version replaces app/ (including assets/) and keeps data/.
    let v2_logo = png(512, 512, 2);
    // The bundled v2 source is a fresh tree without the nested v1 file.
    std::fs::remove_dir_all(bundled.join("brand")).unwrap();
    write_app(
        &bundled.join("brand"),
        &manifest("brand", "release", "0.2.0", extra),
        &[("assets/logo.png", &v2_logo)],
    );
    write_ui(&bundled.join("brand"));
    let manager = AppManager::new(config).unwrap();
    let summary = manager.get(&key).unwrap();
    assert_eq!(summary.version, "0.2.0");
    let rev_v2 = summary.logo.unwrap();
    assert_ne!(rev_v2, rev_v1);
    assert_eq!(manager.logo(&key).unwrap().bytes, v2_logo);
    assert!(!release_root
        .join("brand/app/assets/nested/readme.txt")
        .exists());
    assert_eq!(
        std::fs::read_to_string(release_root.join("brand/data/user.txt")).unwrap(),
        "keep me"
    );
    let _ = std::fs::remove_dir_all(root);
}
