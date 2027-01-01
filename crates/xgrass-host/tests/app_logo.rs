//! `GET /api/apps/logo` end to end against the real `xgrass-harness` binary
//! with an isolated data directory and an isolated built-in apps tree.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use xgrass_host::ReadyInfo;

struct RunningChild {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl RunningChild {
    async fn stop(mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = stdin.write_all(b"shutdown\n").await;
            let _ = stdin.flush().await;
        }
        let _ = tokio::time::timeout(Duration::from_secs(20), self.child.wait()).await;
        let _ = self.child.start_kill();
    }
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

async fn spawn_harness(
    home: &Path,
    builtin_apps: &Path,
    manage_token: &str,
) -> (RunningChild, ReadyInfo) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xgrass-harness"));
    command
        .arg("--port")
        .arg("0")
        .arg("--ensure-key")
        .env("XGRASS_MANAGE_TOKEN", manage_token)
        .env("XGRASS_HOME", home)
        .env("XGRASS_DATA_DIR", home.join("data"))
        .env("XGRASS_WORKDIR", home.join("work"))
        .env("XGRASS_BUILTIN_APPS", builtin_apps)
        .env(
            "XGRASS_BUILTIN_SKILLS",
            workspace_root().join("built-in-skills"),
        )
        .env("XGRASS_ALLOWED_ORIGINS", "http://localhost:5173")
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("no_proxy", "127.0.0.1,localhost")
        .env_remove("XGRASS_SERVER_URL")
        .env_remove("PORT")
        .env_remove("XGRASS_PORT")
        .env_remove("XGRASS_HARNESS_PORT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().expect("spawn harness");
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(_)) = lines.next_line().await {}
    });
    let mut lines = BufReader::new(stdout).lines();
    let first = tokio::time::timeout(Duration::from_secs(90), lines.next_line())
        .await
        .expect("ready timeout")
        .unwrap()
        .unwrap();
    let ready: ReadyInfo = serde_json::from_str(&first).unwrap();
    let stdin = child.stdin.take();
    (RunningChild { child, stdin }, ready)
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap()
}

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

fn write_app(app_root: &Path, manifest: &Value, logo: Option<(&str, Vec<u8>)>) {
    let app = app_root.join("app");
    std::fs::create_dir_all(app.join("ui")).unwrap();
    std::fs::write(app.join("ui/index.html"), b"<h1>x</h1>").unwrap();
    std::fs::write(
        app.join("app.json"),
        serde_json::to_string_pretty(manifest).unwrap(),
    )
    .unwrap();
    if let Some((relative, bytes)) = logo {
        let path = app.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

fn manifest(id: &str, channel: &str, logo: Option<&str>) -> Value {
    let mut value = json!({
        "id": id,
        "name": format!("Logo {id}"),
        "version": "0.1.0",
        "description": "logo endpoint test",
        "icon": "🧪",
        "channel": channel,
        "ui": { "type": "static", "entry": "ui/index.html" }
    });
    if let Some(logo) = logo {
        value["logo"] = json!(logo);
    }
    value
}

fn header(response: &reqwest::Response, name: &str) -> String {
    response
        .headers()
        .get(name)
        .unwrap_or_else(|| panic!("missing header {name}"))
        .to_str()
        .unwrap()
        .to_string()
}

async fn error_body(response: reqwest::Response) -> Value {
    response.json().await.expect("json error body")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn logo_endpoint_serves_png_with_cache_semantics_errors_and_shared_auth() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("harness");
    let bundled = temp.path().join("bundled");
    let release_apps = home.join("apps");
    let dev_apps = home.join("work/tasks/7/apps");

    // Built-in (seeded), ordinary release, release with a bad logo, release
    // without a logo, and a dev app.
    let builtin_logo = png(512, 512, 5);
    write_app(
        &bundled.join("brandbuiltin"),
        &manifest("brandbuiltin", "release", Some("assets/logo.png")),
        Some(("assets/logo.png", builtin_logo.clone())),
    );
    let release_logo = png(256, 256, 1);
    write_app(
        &release_apps.join("logoapp"),
        &manifest("logoapp", "release", Some("assets/logo.png")),
        Some(("assets/logo.png", release_logo.clone())),
    );
    write_app(
        &release_apps.join("badlogo"),
        &manifest("badlogo", "release", Some("assets/logo.png")),
        Some(("assets/logo.png", png(256, 128, 2))),
    );
    write_app(
        &release_apps.join("nologo"),
        &manifest("nologo", "release", None),
        None,
    );
    let dev_logo = png(128, 128, 3);
    write_app(
        &dev_apps.join("devlogo"),
        &manifest("devlogo", "dev", Some("assets/logo.png")),
        Some(("assets/logo.png", dev_logo.clone())),
    );

    let manage_token = "manage_logo_token_0123456789abcdef0123456789";
    let (running, ready) = spawn_harness(&home, &bundled, manage_token).await;
    let base = format!("http://127.0.0.1:{}", ready.port);
    let http = client();

    // The protected relay default does not lock LAN.
    for path in ["/api/apps", "/api/apps/logo?key=release%3Alogoapp"] {
        let none = http.get(format!("{base}{path}")).send().await.unwrap();
        assert_eq!(none.status(), 200, "open LAN {path}");
        let wrong = http
            .get(format!("{base}{path}"))
            .bearer_auth("xgk_not_a_real_key")
            .send()
            .await
            .unwrap();
        assert_eq!(wrong.status(), 200, "open LAN ignores unknown key {path}");
    }

    let created: Value = http
        .post(format!("{base}/api/node/keys"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Logo reader"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let token = created["token"].as_str().unwrap().to_string();

    // --- summary contract through GET /api/apps ---------------------------
    let list: Value = http
        .get(format!("{base}/api/apps"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let apps = list["apps"].as_array().unwrap();
    let find = |key: &str| -> &Value {
        apps.iter()
            .find(|app| app["key"] == key)
            .unwrap_or_else(|| panic!("{key} missing from {list}"))
    };
    let rev_of = |key: &str| -> String { find(key)["logo"].as_str().unwrap().to_string() };
    for key in ["release:logoapp", "release:brandbuiltin", "dev:7:devlogo"] {
        let rev = rev_of(key);
        assert_eq!(rev.len(), 12, "{key}");
        assert!(rev.bytes().all(|b| b.is_ascii_hexdigit()), "{key}");
        let text = find(key).to_string();
        assert!(!text.contains("assets/logo.png"), "{text}");
        assert!(!text.contains(temp.path().to_str().unwrap()), "{text}");
    }
    assert_eq!(find("release:brandbuiltin")["builtin"], true);
    assert!(find("release:badlogo").get("logo").is_none());
    assert!(find("release:nologo").get("logo").is_none());
    assert_eq!(find("release:badlogo")["icon"], "🧪");
    let diagnostics = list["diagnostics"].as_array().unwrap();
    let bad = diagnostics
        .iter()
        .find(|d| d["key"] == "release:badlogo")
        .expect("diagnostic for the invalid logo");
    assert!(bad["message"].as_str().unwrap().contains("square"));
    assert!(!bad.to_string().contains(temp.path().to_str().unwrap()));

    // --- 200 + headers + cache semantics -----------------------------------
    let rev = rev_of("release:logoapp");
    let url = format!("{base}/api/apps/logo?key=release%3Alogoapp");
    let response = http.get(&url).bearer_auth(&token).send().await.unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(header(&response, "content-type"), "image/png");
    assert_eq!(header(&response, "x-content-type-options"), "nosniff");
    assert_eq!(header(&response, "etag"), format!("\"{rev}\""));
    assert_eq!(header(&response, "cache-control"), "private, no-cache");
    assert_eq!(response.bytes().await.unwrap().to_vec(), release_logo);

    // Unencoded `:` is accepted too; matching rev -> immutable.
    let response = http
        .get(format!(
            "{base}/api/apps/logo?key=release:logoapp&rev={rev}"
        ))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(
        header(&response, "cache-control"),
        "private, max-age=31536000, immutable"
    );
    assert_eq!(header(&response, "etag"), format!("\"{rev}\""));
    assert_eq!(response.bytes().await.unwrap().to_vec(), release_logo);

    // Stale / empty rev must revalidate but still serves the current bytes.
    for query in ["rev=000000000000", "rev="] {
        let response = http
            .get(format!(
                "{base}/api/apps/logo?key=release%3Alogoapp&{query}"
            ))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200, "{query}");
        assert_eq!(header(&response, "cache-control"), "private, no-cache");
        assert_eq!(header(&response, "etag"), format!("\"{rev}\""));
    }

    // --- 304 ---------------------------------------------------------------
    for (label, value) in [
        ("strong", format!("\"{rev}\"")),
        ("weak", format!("W/\"{rev}\"")),
        ("list", format!("\"zzzz\", \"{rev}\"")),
        ("star", "*".to_string()),
    ] {
        let response = http
            .get(&url)
            .bearer_auth(&token)
            .header("if-none-match", value)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 304, "{label}");
        assert_eq!(header(&response, "etag"), format!("\"{rev}\""));
        assert_eq!(header(&response, "cache-control"), "private, no-cache");
        assert_eq!(header(&response, "x-content-type-options"), "nosniff");
        assert!(response.bytes().await.unwrap().is_empty(), "{label}");
    }
    let response = http
        .get(format!("{url}&rev={rev}"))
        .bearer_auth(&token)
        .header("if-none-match", format!("\"{rev}\""))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 304);
    assert_eq!(
        header(&response, "cache-control"),
        "private, max-age=31536000, immutable"
    );
    let response = http
        .get(&url)
        .bearer_auth(&token)
        .header("if-none-match", "\"another\"")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    // --- built-in and dev apps use the same endpoint -----------------------
    let response = http
        .get(format!("{base}/api/apps/logo?key=release%3Abrandbuiltin"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.bytes().await.unwrap().to_vec(), builtin_logo);
    assert_eq!(
        std::fs::read(release_apps.join("brandbuiltin/app/assets/logo.png")).unwrap(),
        builtin_logo,
        "the seeded built-in app carries assets/ with it"
    );
    let response = http
        .get(format!("{base}/api/apps/logo?key=dev%3A7%3Adevlogo"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.bytes().await.unwrap().to_vec(), dev_logo);

    // --- 404: unknown app, no logo, invalid logo; never a path --------------
    for key in [
        "release%3Aghost",
        "release%3Anologo",
        "release%3Abadlogo",
        "dev%3A8%3Adevlogo",
    ] {
        let response = http
            .get(format!("{base}/api/apps/logo?key={key}"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 404, "{key}");
        let body = error_body(response).await;
        assert_eq!(body["code"], "not_found", "{key}");
        assert!(body["message"].is_string());
        assert!(
            !body.to_string().contains(temp.path().to_str().unwrap()),
            "{key}: {body}"
        );
    }

    // --- 400: malformed query or key -----------------------------------------
    for query in [
        "",
        "rev=abc",
        "key=",
        "key=release",
        "key=nonsense",
        "key=release%3A",
        "key=dev%3Aabc%3Ax",
        "key=dev%3A7",
        "key=release%3ABad_ID",
        "key=release%3Alogoapp&extra=1",
        "key=release%3Alogoapp&key=release%3Anologo",
        "key=release%3Alogoapp&rev=a%2Fb",
        "key=release%3A..%2F..%2Fx",
    ] {
        let response = http
            .get(format!("{base}/api/apps/logo?{query}"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 400, "{query}");
        assert_eq!(
            error_body(response).await["code"],
            "invalid_input",
            "{query}"
        );
    }
    let long_rev = "a".repeat(65);
    let response = http
        .get(format!(
            "{base}/api/apps/logo?key=release%3Alogoapp&rev={long_rev}"
        ))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);

    // --- auth: identical to GET /api/apps once a user key exists ---------------
    for path in ["/api/apps", "/api/apps/logo?key=release%3Alogoapp"] {
        let none = http.get(format!("{base}{path}")).send().await.unwrap();
        assert_eq!(none.status(), 401, "locked LAN {path}");
        let wrong = http
            .get(format!("{base}{path}"))
            .bearer_auth("xgk_not_a_real_key")
            .send()
            .await
            .unwrap();
        assert_eq!(wrong.status(), 401, "locked LAN rejects unknown key {path}");
        let manage = http
            .get(format!("{base}{path}"))
            .bearer_auth(manage_token)
            .send()
            .await
            .unwrap();
        assert_eq!(manage.status(), 403, "manage credential {path}");
        assert_eq!(error_body(manage).await["code"], "forbidden");
    }
    // A disallowed Origin is rejected like every other API route.
    let response = http
        .get(&url)
        .bearer_auth(&token)
        .header("origin", "http://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    // Only GET is routed.
    let response = http.post(&url).bearer_auth(&token).send().await.unwrap();
    assert_eq!(response.status(), 405);

    running.stop().await;
}
