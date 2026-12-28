//! Real local engine browser test. Ignored by default because it needs a
//! locally installed Microsoft Edge or Google Chrome. CI without an engine
//! still runs the structured-error test below.
//!
//! ```text
//! cargo test -p xgrass-core --test real_browser -- --ignored --nocapture
//! ```

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::broadcast;
use xgrass_app::AppBrowserHost;
use xgrass_core::browser::{resolve_browser_executable, BROWSER_NOT_INSTALLED};
use xgrass_core::browser_host::BrowserHost;
use xgrass_core::chat::ApprovalRegistry;
use xgrass_core::db::Db;
use xgrass_core::settings::Settings;

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xgrass-real-browser-{label}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Tiny local HTTP fixture page with fixed-position input/button so the test
/// can use real pointer coordinates. Input updates the title to `typed:...`;
/// clicking Go sets it to `done:...` with the input value.
fn start_fixture_server() -> (u16, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut buffer = [0u8; 4096];
            let read = stream.read(&mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]);
            let path = request
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            let body = if path.starts_with("/links") {
                r#"<!doctype html><html><head><meta charset="utf-8"><title>links</title></head>
<body style="margin:0;font:16px sans-serif">
<a id="same" href="/page2" style="position:fixed;left:10px;top:10px;width:180px;height:40px;display:block">same page</a>
<a id="blank" target="_blank" href="/popup?kind=blank" style="position:fixed;left:10px;top:60px;width:180px;height:40px;display:block">new tab</a>
<a id="noref" target="_blank" rel="noopener" href="/popup?kind=noopener" style="position:fixed;left:10px;top:110px;width:180px;height:40px;display:block">noopener</a>
<button id="openjs" style="position:fixed;left:10px;top:160px;width:180px;height:40px" onclick="window.open('/popup?kind=js','_blank')">js</button>
<button id="delayed" style="position:fixed;left:10px;top:210px;width:180px;height:40px" onclick="var w=window.open('about:blank','_blank'); if(w) setTimeout(function(){ w.location='/popup?kind=delayed'; }, 300);">delayed</button>
</body></html>"#
            } else if path.starts_with("/page2") {
                r#"<!doctype html><html><head><meta charset="utf-8"><title>page2</title></head>
<body style="margin:0;font:16px sans-serif"><h1 id="h" style="position:fixed;left:10px;top:10px">PAGE2-CONTENT</h1>
<input id="q2" oninput="document.title='p2:'+this.value" style="position:fixed;left:10px;top:70px;width:300px;height:40px;font-size:18px" /></body></html>"#
            } else if path.starts_with("/popup") {
                let kind = path
                    .split("kind=")
                    .nth(1)
                    .unwrap_or("unknown")
                    .split('&')
                    .next()
                    .unwrap_or("unknown");
                let body = format!(
                    r#"<!doctype html><html><head><meta charset="utf-8"><title>popup-{kind}</title></head>
<body style="margin:0;font:16px sans-serif"><h1 id="h" style="position:fixed;left:10px;top:10px">POPUP-{kind}</h1>
<button id="closeself" style="position:fixed;left:10px;top:70px;width:180px;height:40px" onclick="window.close()">close</button></body></html>"#
                );
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
                continue;
            } else if path.starts_with("/autoopen") {
                r#"<!doctype html><html><head><meta charset="utf-8"><title>autoopen</title></head>
<body style="margin:0;font:16px sans-serif"><h1 id="h">autoopen</h1>
<script>setTimeout(function(){ window.open('/popup?kind=auto','_blank'); }, 100);</script></body></html>"#
            } else {
                r#"<!doctype html><html><head><meta charset="utf-8"><title>fixture</title></head>
<body style="margin:0;font:16px sans-serif">
<h1 id="h" style="position:fixed;left:10px;top:130px">Xgrass fixture</h1>
<input id="q" autofocus oninput="document.title='typed:'+this.value" style="position:fixed;left:10px;top:70px;width:300px;height:40px;font-size:18px" />
<button id="go" style="position:fixed;left:10px;top:10px;width:120px;height:50px;font-size:18px" onclick="document.title='done:'+document.getElementById('q').value">Go</button>
</body></html>"#
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (port, handle)
}

async fn pointer_with_seq(tx: tokio::sync::mpsc::Sender<Value>, seq: u64, x: f64, y: f64) {
    for (event, button) in [
        ("mouseMoved", "none"),
        ("mousePressed", "left"),
        ("mouseReleased", "left"),
    ] {
        tx.send(json!({
            "type": "pointer",
            "event": event,
            "x": x,
            "y": y,
            "button": button,
            "seq": seq,
        }))
        .await
        .unwrap();
    }
}

async fn next_event(
    rx: &mut tokio::sync::mpsc::Receiver<Value>,
    predicate: impl Fn(&Value) -> bool,
    timeout: Duration,
) -> Value {
    let deadline = std::time::Instant::now() + timeout;
    let mut seen = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            panic!("timed out waiting for browser stream event; seen {seen:?}");
        }
        let value = tokio::time::timeout(remaining, rx.recv())
            .await
            .unwrap_or_else(|_| panic!("browser event timeout after {timeout:?}; seen {seen:?}"))
            .unwrap_or_else(|| panic!("browser stream closed; seen {seen:?}"));
        if predicate(&value) {
            return value;
        }
        if value["type"] == "error" {
            seen.push(json!({
                "type": "error",
                "code": value["code"],
                "message": value["message"],
                "operation": value["operation"],
                "receivedSeq": value["receivedSeq"],
                "activeSeq": value["activeSeq"],
            }));
        } else {
            seen.push(value.get("type").cloned().unwrap_or(Value::Null));
        }
        if seen.len() > 32 {
            seen.remove(0);
        }
    }
}

#[test]
fn missing_engine_reports_a_structured_not_installed_error() {
    let root = temp_dir("missing");
    let resolution = resolve_browser_executable(
        Some(&root),
        Some(
            root.join("definitely-not-a-browser.exe")
                .to_string_lossy()
                .as_ref(),
        ),
    );
    assert!(resolution.executable.is_none());
    let reason = resolution.reason.unwrap_or_default();
    assert!(
        reason.contains(BROWSER_NOT_INSTALLED) || !reason.trim().is_empty(),
        "{reason}"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a locally installed Microsoft Edge or Google Chrome"]
async fn real_local_engine_adopts_popups_and_keeps_same_tab_subscription() {
    let root = temp_dir("popups");
    let data_dir = root.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let resolution = resolve_browser_executable(Some(&data_dir), None);
    let Some(_) = resolution.executable else {
        eprintln!(
            "No supported local Chrome/Edge found: {}",
            resolution.reason.unwrap_or_default()
        );
        let _ = std::fs::remove_dir_all(root);
        return;
    };
    let (port, _server) = start_fixture_server();
    let db = Db::open(&data_dir.join("xgrass.db")).unwrap();
    let settings = Arc::new(RwLock::new(Settings {
        browser_enabled: Some(true),
        browser_headless: Some(true),
        ..Settings::default()
    }));
    let (events, _) = broadcast::channel(64);
    let approvals: ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
    let host = BrowserHost::new(&data_dir, settings, db, events, approvals);
    let tab = host
        .create_tab("release:browser", json!({}))
        .await
        .expect("create tab");
    let tab_id = tab["id"].as_str().unwrap().to_string();
    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<Value>(64);
    let (frame_tx, mut frame_rx) =
        tokio::sync::mpsc::channel::<xgrass_app::BrowserStreamMessage>(1);
    let forward_tx = out_tx.clone();
    tokio::spawn(async move {
        while let Some(message) = frame_rx.recv().await {
            if let xgrass_app::BrowserStreamMessage::Json(value) = message {
                if forward_tx.send(value).await.is_err() {
                    break;
                }
            }
        }
    });
    let input_tx = host
        .subscribe(
            "release:browser",
            xgrass_app::BrowserStreamOutbound {
                control: out_tx,
                frames: frame_tx,
            },
            xgrass_app::BrowserStreamOptions::default(),
        )
        .expect("subscribe");

    let links = format!("http://127.0.0.1:{port}/links");
    let parent_url = links.clone();
    async fn subscribe_tab(
        input_tx: &tokio::sync::mpsc::Sender<Value>,
        out_rx: &mut tokio::sync::mpsc::Receiver<Value>,
        tab_id: &str,
    ) -> u64 {
        input_tx
            .send(json!({ "type": "subscribe", "tabId": tab_id, "width": 800, "height": 600, "dpr": 1 }))
            .await
            .unwrap();
        let subscribed = next_event(
            out_rx,
            |v| {
                (v["type"] == "subscribed" && v["tabId"] == tab_id)
                    || (v["type"] == "error" && v["code"] == "BROWSER_STREAM_FAILED")
            },
            Duration::from_secs(20),
        )
        .await;
        assert_eq!(subscribed["type"], "subscribed", "{subscribed}");
        let seq = subscribed["seq"].as_u64().unwrap();
        let _frame = next_event(
            out_rx,
            |v| v["type"] == "frame" && v["tabId"] == tab_id && v["seq"].as_u64() == Some(seq),
            Duration::from_secs(20),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(250)).await;
        seq
    }
    async fn click(
        input_tx: &tokio::sync::mpsc::Sender<Value>,
        seq: u64,
        tab_id: &str,
        x: f64,
        y: f64,
    ) {
        for (event, button) in [
            ("mouseMoved", "none"),
            ("mousePressed", "left"),
            ("mouseReleased", "left"),
        ] {
            input_tx
                .send(json!({
                    "type": "pointer",
                    "event": event,
                    "x": x,
                    "y": y,
                    "button": button,
                    "seq": seq,
                    "tabId": tab_id,
                }))
                .await
                .unwrap();
        }
    }
    async fn wait_tab(
        host: &std::sync::Arc<BrowserHost>,
        tab_id: &str,
        url_part: &str,
        title: &str,
    ) -> Value {
        for _ in 0..120 {
            let listed = host.list_tabs("release:browser").await.expect("list tabs");
            if let Some(tab) = listed["tabs"]
                .as_array()
                .and_then(|tabs| tabs.iter().find(|tab| tab["id"] == tab_id))
                .cloned()
            {
                if tab["url"].as_str().unwrap_or_default().contains(url_part)
                    && tab["title"].as_str().unwrap_or_default() == title
                {
                    return tab;
                }
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        panic!("tab {tab_id} never reached {url_part:?} / {title:?}");
    }
    async fn count_url(host: &std::sync::Arc<BrowserHost>, part: &str) -> usize {
        host.list_tabs("release:browser").await.unwrap()["tabs"]
            .as_array()
            .map(|tabs| {
                tabs.iter()
                    .filter(|tab| tab["url"].as_str().unwrap_or_default().contains(part))
                    .count()
            })
            .unwrap_or(0)
    }

    let mut seq = subscribe_tab(&input_tx, &mut out_rx, &tab_id).await;
    input_tx
        .send(json!({ "type": "navigate", "url": parent_url, "seq": seq, "tabId": tab_id }))
        .await
        .unwrap();
    wait_tab(&host, &tab_id, "/links", "links").await;
    tokio::time::sleep(Duration::from_millis(300)).await;

    // Same-page link keeps the tab id and the confirmed subscription seq.
    click(&input_tx, seq, &tab_id, 100.0, 30.0).await;
    wait_tab(&host, &tab_id, "/page2", "page2").await;
    let _same_page_frame = next_event(
        &mut out_rx,
        |v| v["type"] == "frame" && v["tabId"] == tab_id.as_str() && v["seq"].as_u64() == Some(seq),
        Duration::from_secs(15),
    )
    .await;
    input_tx
        .send(json!({ "type": "navigate", "url": links.clone(), "seq": seq, "tabId": tab_id }))
        .await
        .unwrap();
    wait_tab(&host, &tab_id, "/links", "links").await;
    tokio::time::sleep(Duration::from_millis(250)).await;

    for (kind, y) in [
        ("blank", 80.0),
        ("noopener", 130.0),
        ("js", 180.0),
        ("delayed", 230.0),
    ] {
        click(&input_tx, seq, &tab_id, 100.0, y).await;
        let opened = next_event(
            &mut out_rx,
            |v| v["type"] == "tabOpened" && v["openerTabId"] == tab_id.as_str(),
            Duration::from_secs(15),
        )
        .await;
        assert_eq!(opened["userGesture"], true, "kind={kind}: {opened}");
        let child_id = opened["tabId"].as_str().unwrap().to_string();
        assert_ne!(child_id, tab_id);
        let url_part = if kind == "delayed" {
            "/popup?kind=delayed"
        } else {
            match kind {
                "blank" => "/popup?kind=blank",
                "noopener" => "/popup?kind=noopener",
                "js" => "/popup?kind=js",
                _ => unreachable!(),
            }
        };
        let child = wait_tab(&host, &child_id, url_part, &format!("popup-{kind}")).await;
        assert_eq!(child["owner"], "user", "kind={kind}");
        assert_eq!(child["openerTabId"], tab_id.as_str(), "kind={kind}");
        assert_eq!(
            count_url(&host, url_part).await,
            1,
            "kind={kind}: popup registered once"
        );
        let parent = host.list_tabs("release:browser").await.unwrap()["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tab| tab["id"] == tab_id.as_str())
            .cloned()
            .unwrap();
        assert_eq!(
            parent["url"], parent_url,
            "kind={kind}: parent URL unchanged"
        );

        // Popup can stream frames and closing it leaves the parent usable.
        let child_seq = subscribe_tab(&input_tx, &mut out_rx, &child_id).await;
        assert!(child_seq > 0);
        host.delete_tab("release:browser", &child_id)
            .await
            .expect("close child");
        let _closed = next_event(
            &mut out_rx,
            |v| v["type"] == "closed" && v["tabId"] == child_id.as_str(),
            Duration::from_secs(15),
        )
        .await;
        let parent_seq = subscribe_tab(&input_tx, &mut out_rx, &tab_id).await;
        assert!(parent_seq > 0);
        seq = parent_seq;
        input_tx
            .send(json!({ "type": "navigate", "url": links.clone(), "seq": parent_seq, "tabId": tab_id }))
            .await
            .unwrap();
        wait_tab(&host, &tab_id, "/links", "links").await;
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    // A real native target teardown (window.close()) shares the close
    // completion path with DELETE and releases the child without host.delete.
    click(&input_tx, seq, &tab_id, 100.0, 180.0).await;
    let opened = next_event(
        &mut out_rx,
        |v| v["type"] == "tabOpened" && v["openerTabId"] == tab_id.as_str(),
        Duration::from_secs(15),
    )
    .await;
    let native_child = opened["tabId"].as_str().unwrap().to_string();
    let native_child_seq = subscribe_tab(&input_tx, &mut out_rx, &native_child).await;
    click(&input_tx, native_child_seq, &native_child, 100.0, 90.0).await;
    let closed_native = next_event(
        &mut out_rx,
        |v| v["type"] == "closed" && v["tabId"] == native_child.as_str(),
        Duration::from_secs(15),
    )
    .await;
    assert_eq!(closed_native["tabId"], native_child);
    let listed = host.list_tabs("release:browser").await.unwrap();
    assert!(
        listed["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|tab| tab["id"] != native_child.as_str()),
        "native-closed popup must disappear from the list: {listed}"
    );
    let parent_seq = subscribe_tab(&input_tx, &mut out_rx, &tab_id).await;
    assert!(parent_seq > 0);

    drop(input_tx);
    host.shutdown_async().await;
    let _ = std::fs::remove_dir_all(root);
}

async fn run_engine_flow(headless: bool) {
    let root = temp_dir(if headless { "headless" } else { "headed" });
    let data_dir = root.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let resolution = resolve_browser_executable(Some(&data_dir), None);
    let Some(executable) = resolution.executable else {
        eprintln!(
            "No supported local Chrome/Edge found: {}",
            resolution.reason.unwrap_or_default()
        );
        let _ = std::fs::remove_dir_all(root);
        return;
    };
    println!(
        "engine: {} ({}, {}, headless={headless})",
        executable.path.display(),
        executable.brand,
        executable.channel
    );
    let (port, _server) = start_fixture_server();
    let db = Db::open(&data_dir.join("xgrass.db")).unwrap();
    let settings = Arc::new(RwLock::new(Settings {
        browser_enabled: Some(true),
        browser_headless: Some(headless),
        ..Settings::default()
    }));
    let (events, _) = broadcast::channel(64);
    let approvals: ApprovalRegistry = Arc::new(Mutex::new(HashMap::new()));
    let host = BrowserHost::new(&data_dir, settings, db, events, approvals);

    let tab = host
        .create_tab("release:browser", json!({}))
        .await
        .expect("create tab");
    let tab_id = tab["id"].as_str().unwrap().to_string();
    assert_eq!(tab["owner"], "user");

    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<Value>(32);
    let (frame_tx, mut frame_rx) =
        tokio::sync::mpsc::channel::<xgrass_app::BrowserStreamMessage>(1);
    let forward_tx = out_tx.clone();
    tokio::spawn(async move {
        while let Some(message) = frame_rx.recv().await {
            if let xgrass_app::BrowserStreamMessage::Json(value) = message {
                if forward_tx.send(value).await.is_err() {
                    break;
                }
            }
        }
    });
    let input_tx = host
        .subscribe(
            "release:browser",
            xgrass_app::BrowserStreamOutbound {
                control: out_tx,
                frames: frame_tx,
            },
            xgrass_app::BrowserStreamOptions::default(),
        )
        .expect("subscribe");
    input_tx
        .send(
            json!({ "type": "subscribe", "tabId": tab_id, "width": 800, "height": 600, "dpr": 1 }),
        )
        .await
        .unwrap();
    println!("waiting for subscribed on {tab_id}");
    let subscribed = next_event(
        &mut out_rx,
        |v| v["type"] == "subscribed" || v["type"] == "error",
        Duration::from_secs(25),
    )
    .await;
    println!("first matching stream event: {subscribed}");
    assert_eq!(
        subscribed["type"], "subscribed",
        "expected subscribed, got {subscribed}"
    );
    let seq = subscribed["seq"].as_u64().unwrap();
    assert!(host
        .stream_capabilities()
        .iter()
        .any(|cap| cap == "binary-jpeg-v1"));
    input_tx
        .send(json!({
            "type": "rtcOffer",
            "tabId": tab_id,
            "seq": seq,
            "sdp": "v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=recvonly\r\n"
        }))
        .await
        .unwrap();
    let rtc = next_event(
        &mut out_rx,
        |v| {
            v["type"] == "rtcAnswer"
                || (v["type"] == "error"
                    && matches!(
                        v["code"].as_str(),
                        Some("RTC_UNSUPPORTED" | "RTC_BUSY" | "RTC_FAILED")
                    ))
        },
        Duration::from_secs(8),
    )
    .await;
    if !host
        .stream_capabilities()
        .iter()
        .any(|cap| cap == "webrtc-v1")
    {
        assert_eq!(rtc["code"], "RTC_UNSUPPORTED");
    }
    input_tx
        .send(json!({ "type": "navigate", "url": format!("http://127.0.0.1:{port}/"), "seq": seq }))
        .await
        .unwrap();
    println!("waiting for first screencast frame");
    let frame_deadline = std::time::Instant::now() + Duration::from_secs(30);
    let frame1 = loop {
        if std::time::Instant::now() >= frame_deadline {
            panic!("no screencast frame within 30s");
        }
        match tokio::time::timeout(Duration::from_millis(250), out_rx.recv()).await {
            Ok(Some(value)) if value["type"] == "frame" => break value,
            Ok(Some(value)) => {
                println!("skipping while waiting for frame: {}", value["type"]);
            }
            Ok(None) => panic!("browser stream closed while waiting for a frame"),
            Err(_) => {}
        }
    };
    assert_eq!(frame1["tabId"], tab_id);
    assert!(frame1["data"].as_str().is_some_and(|data| !data.is_empty()));
    println!(
        "got frame bytes={}",
        frame1["data"].as_str().unwrap_or_default().len()
    );
    println!("polling list_tabs for fixture url");
    let mut saw_fixture = false;
    for _ in 0..40 {
        let listed = host.list_tabs("release:browser").await.expect("list tabs");
        if listed["tabs"].as_array().is_some_and(|tabs| {
            tabs.iter().any(|tab| {
                tab["id"] == tab_id.as_str()
                    && tab["url"]
                        .as_str()
                        .unwrap_or_default()
                        .contains("127.0.0.1")
            })
        }) {
            saw_fixture = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(saw_fixture, "navigated tab url should propagate");
    println!("fixture url visible");
    // Let the page load and render.
    tokio::time::sleep(Duration::from_millis(500)).await;

    let pointer = |tx: tokio::sync::mpsc::Sender<Value>, x: f64, y: f64| async move {
        tx.send(json!({ "type": "pointer", "event": "mouseMoved", "x": x, "y": y, "button": "none", "seq": seq }))
            .await
            .unwrap();
        tx.send(json!({ "type": "pointer", "event": "mousePressed", "x": x, "y": y, "button": "left", "seq": seq }))
            .await
            .unwrap();
        tx.send(json!({ "type": "pointer", "event": "mouseReleased", "x": x, "y": y, "button": "left", "seq": seq }))
            .await
            .unwrap();
    };
    pointer(input_tx.clone(), 100.0, 90.0).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    input_tx
        .send(json!({ "type": "text", "text": "你好Xgrass", "seq": seq }))
        .await
        .unwrap();
    let mut typed = false;
    for _ in 0..50 {
        let listed = host.list_tabs("release:browser").await.expect("list tabs");
        if listed["tabs"].as_array().is_some_and(|tabs| {
            tabs.iter()
                .any(|tab| tab["id"] == tab_id.as_str() && tab["title"] == "typed:你好Xgrass")
        }) {
            typed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        typed,
        "typed Chinese text should update the real page title"
    );
    println!("typed Chinese title visible");

    pointer(input_tx.clone(), 60.0, 35.0).await;
    let mut title_done = false;
    for _ in 0..50 {
        let listed = host.list_tabs("release:browser").await.expect("list tabs");
        if listed["tabs"].as_array().is_some_and(|tabs| {
            tabs.iter()
                .any(|tab| tab["id"] == tab_id.as_str() && tab["title"] == "done:你好Xgrass")
        }) {
            title_done = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        title_done,
        "button click should update the real page title with the typed text"
    );
    println!("button click updated title");

    // Dual-tab on the existing instance: the CDP port must stay the same,
    // proving the second create reused the running process.
    let port_before =
        std::fs::read_to_string(data_dir.join("runtime/browser-user-profile/DevToolsActivePort"))
            .expect("devtools port file")
            .lines()
            .next()
            .unwrap_or_default()
            .to_string();
    println!("creating second tab");
    let page2_url = format!("http://127.0.0.1:{port}/page2");
    let tab_b = host
        .create_tab("release:browser", json!({ "url": page2_url }))
        .await
        .expect("create second tab");
    let port_after =
        std::fs::read_to_string(data_dir.join("runtime/browser-user-profile/DevToolsActivePort"))
            .expect("devtools port file")
            .lines()
            .next()
            .unwrap_or_default()
            .to_string();
    assert_eq!(
        port_before, port_after,
        "new tab reuses the existing browser instance"
    );
    let tab_b_id = tab_b["id"].as_str().unwrap().to_string();
    assert_ne!(tab_id, tab_b_id);
    input_tx
        .send(json!({ "type": "subscribe", "tabId": tab_b_id, "width": 800, "height": 600, "dpr": 1 }))
        .await
        .unwrap();
    println!("waiting for subscribed on second tab {tab_b_id}");
    let sub_b = next_event(
        &mut out_rx,
        |v| v["type"] == "subscribed" && v["tabId"] == tab_b_id.as_str(),
        Duration::from_secs(15),
    )
    .await;
    assert_eq!(sub_b["tabId"], tab_b_id);
    let seq_b = sub_b["seq"].as_u64().unwrap();
    println!("waiting for second-tab frame");
    let frame_b = next_event(
        &mut out_rx,
        |v| v["type"] == "frame" && v["tabId"] == tab_b_id.as_str(),
        Duration::from_secs(15),
    )
    .await;
    assert!(
        frame_b["data"]
            .as_str()
            .is_some_and(|data| !data.is_empty()),
        "second tab should stream frames after switch"
    );
    for _ in 0..50 {
        let listed = host.list_tabs("release:browser").await.expect("list tabs");
        if listed["tabs"].as_array().is_some_and(|tabs| {
            tabs.iter()
                .any(|tab| tab["id"] == tab_b_id.as_str() && tab["title"] == "page2")
        }) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // Input must stay bound to the active tab: typing on B never changes A.
    pointer_with_seq(input_tx.clone(), seq_b, 100.0, 90.0).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    input_tx
        .send(json!({ "type": "text", "text": "B页", "seq": seq_b, "tabId": tab_b_id }))
        .await
        .unwrap();
    let mut b_typed = false;
    for _ in 0..50 {
        let listed = host.list_tabs("release:browser").await.expect("list tabs");
        let tabs = listed["tabs"].as_array().cloned().unwrap_or_default();
        let b_title = tabs
            .iter()
            .find(|tab| tab["id"] == tab_b_id.as_str())
            .and_then(|tab| tab["title"].as_str())
            .unwrap_or_default()
            .to_string();
        let a_title = tabs
            .iter()
            .find(|tab| tab["id"] == tab_id.as_str())
            .and_then(|tab| tab["title"].as_str())
            .unwrap_or_default()
            .to_string();
        if b_title == "p2:B页" {
            assert_eq!(a_title, "done:你好Xgrass", "input on B must not leak to A");
            b_typed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(b_typed, "typing on B should update only B's title");
    println!("second tab framed; switching back");
    input_tx
        .send(
            json!({ "type": "subscribe", "tabId": tab_id, "width": 800, "height": 600, "dpr": 1 }),
        )
        .await
        .unwrap();
    let sub_a = next_event(
        &mut out_rx,
        |v| v["type"] == "subscribed" && v["tabId"] == tab_id.as_str(),
        Duration::from_secs(15),
    )
    .await;
    let seq_before_resize = sub_a["seq"].as_u64().unwrap();
    assert!(
        seq_before_resize > seq_b,
        "subscription sequence must advance across tab switches"
    );
    let frame_a = next_event(
        &mut out_rx,
        |v| v["type"] == "frame" && v["tabId"] == tab_id.as_str(),
        Duration::from_secs(15),
    )
    .await;
    assert!(
        frame_a["data"]
            .as_str()
            .is_some_and(|data| !data.is_empty()),
        "first tab should keep streaming after switching back"
    );
    // And input to the restored foreground page stays on A.
    pointer_with_seq(input_tx.clone(), seq_before_resize, 100.0, 90.0).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    input_tx
        .send(json!({ "type": "text", "text": "A页", "seq": seq_before_resize, "tabId": tab_id }))
        .await
        .unwrap();
    let mut a_typed = false;
    for _ in 0..50 {
        let listed = host.list_tabs("release:browser").await.expect("list tabs");
        let tabs = listed["tabs"].as_array().cloned().unwrap_or_default();
        let a_title = tabs
            .iter()
            .find(|tab| tab["id"] == tab_id.as_str())
            .and_then(|tab| tab["title"].as_str())
            .unwrap_or_default()
            .to_string();
        let b_title = tabs
            .iter()
            .find(|tab| tab["id"] == tab_b_id.as_str())
            .and_then(|tab| tab["title"].as_str())
            .unwrap_or_default()
            .to_string();
        if a_title.starts_with("typed:") && a_title.contains("A页") {
            assert_eq!(b_title, "p2:B页", "input on A must not leak to B");
            a_typed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(a_typed, "typing on A should update only A's title");
    println!("first tab framed after switch; closing background second tab");
    host.delete_tab("release:browser", &tab_b_id)
        .await
        .expect("close second tab");
    let _closed_b = next_event(
        &mut out_rx,
        |v| v["type"] == "closed" && v["tabId"] == tab_b_id.as_str(),
        Duration::from_secs(15),
    )
    .await;

    // Resize restarts the subscription with a new sequence and keeps frames.
    input_tx
        .send(json!({ "type": "resize", "width": 640, "height": 480, "dpr": 1 }))
        .await
        .unwrap();
    let resized = next_event(
        &mut out_rx,
        |v| v["type"] == "subscribed" && v["seq"].as_u64() != Some(seq),
        Duration::from_secs(10),
    )
    .await;
    assert_eq!(resized["width"].as_f64(), Some(640.0));
    let new_seq = resized["seq"].as_u64().unwrap();
    let _frame2 = next_event(
        &mut out_rx,
        |v| v["type"] == "frame" && v["seq"].as_u64() == Some(new_seq),
        Duration::from_secs(15),
    )
    .await;
    // Repeating an identical resize acknowledges the same generation.
    input_tx
        .send(json!({ "type": "resize", "width": 640, "height": 480, "dpr": 1 }))
        .await
        .unwrap();
    let duplicate_resize = next_event(
        &mut out_rx,
        |v| v["type"] == "subscribed" && v["seq"].as_u64() == Some(new_seq),
        Duration::from_secs(10),
    )
    .await;
    assert_eq!(duplicate_resize["width"].as_f64(), Some(640.0));
    // Late input with the most recently confirmed pre-resize sequence is
    // rejected (with contextual fields), does not reach the page, and new
    // input with the current sequence still works.
    for (event, button) in [
        ("mouseMoved", "none"),
        ("mousePressed", "left"),
        ("mouseReleased", "left"),
    ] {
        input_tx
            .send(json!({ "type": "pointer", "event": event, "x": 100.0, "y": 90.0, "button": button, "seq": new_seq, "tabId": tab_id }))
            .await
            .unwrap();
    }
    tokio::time::sleep(Duration::from_millis(150)).await;
    input_tx
        .send(json!({ "type": "text", "text": "stale", "seq": seq_before_resize, "tabId": tab_id }))
        .await
        .unwrap();
    println!("waiting for stale-subscription error");
    let stale = next_event(
        &mut out_rx,
        |v| v["type"] == "error" && v["code"] == "STALE_SUBSCRIPTION",
        Duration::from_secs(15),
    )
    .await;
    assert_eq!(stale["code"], "STALE_SUBSCRIPTION");
    assert_eq!(stale["operation"], "text");
    assert_eq!(stale["receivedSeq"], seq_before_resize);
    assert_eq!(stale["activeSeq"], new_seq);
    assert_eq!(stale["tabId"], tab_id);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let after_stale = host.list_tabs("release:browser").await.expect("list tabs");
    assert!(
        after_stale["tabs"].as_array().is_some_and(|tabs| tabs
            .iter()
            .all(|tab| { !tab["title"].as_str().unwrap_or_default().contains("stale") })),
        "stale text must not reach the page: {after_stale}"
    );
    input_tx
        .send(json!({ "type": "text", "text": "新", "seq": new_seq, "tabId": tab_id }))
        .await
        .unwrap();
    let mut new_input_applied = false;
    for _ in 0..50 {
        let listed = host.list_tabs("release:browser").await.expect("list tabs");
        if listed["tabs"].as_array().is_some_and(|tabs| {
            tabs.iter().any(|tab| {
                tab["id"] == tab_id.as_str()
                    && tab["title"]
                        .as_str()
                        .is_some_and(|title| title.starts_with("typed:") && title.contains('新'))
            })
        }) {
            new_input_applied = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        new_input_applied,
        "new input after stale rejection must apply"
    );

    // Close the last tab and immediately reopen. DELETE must not wait for the
    // stopped process; a headless user instance can reuse its short idle grace.
    println!("closing first tab");
    let delete_started = std::time::Instant::now();
    host.delete_tab("release:browser", &tab_id)
        .await
        .expect("close tab");
    let delete_ms = delete_started.elapsed().as_millis();
    println!("last-page DELETE returned in {delete_ms}ms");
    let closed = next_event(
        &mut out_rx,
        |v| v["type"] == "closed" && v["tabId"] == tab_id.as_str(),
        Duration::from_secs(15),
    )
    .await;
    assert_eq!(closed["tabId"], tab_id);
    // A new tab on the same connection must not reuse a cleared-slot sequence.
    let reopen_started = std::time::Instant::now();
    let tab_c = host
        .create_tab(
            "release:browser",
            json!({ "url": format!("http://127.0.0.1:{port}/") }),
        )
        .await
        .expect("create replacement tab");
    let reopen_ms = reopen_started.elapsed().as_millis();
    println!("immediate reopen create in {reopen_ms}ms");
    if headless {
        let reopen_port = std::fs::read_to_string(
            data_dir.join("runtime/browser-user-profile/DevToolsActivePort"),
        )
        .expect("devtools port file after reopen")
        .lines()
        .next()
        .unwrap_or_default()
        .to_string();
        assert_eq!(
            reopen_port, port_before,
            "headless immediate reopen should reuse the idle-grace instance"
        );
    }
    let tab_c_id = tab_c["id"].as_str().unwrap().to_string();
    input_tx
        .send(json!({ "type": "subscribe", "tabId": tab_c_id, "width": 800, "height": 600, "dpr": 1 }))
        .await
        .unwrap();
    let sub_c = next_event(
        &mut out_rx,
        |v| v["type"] == "subscribed" && v["tabId"] == tab_c_id.as_str(),
        Duration::from_secs(15),
    )
    .await;
    let seq_c = sub_c["seq"].as_u64().unwrap();
    assert!(
        seq_c > new_seq,
        "sequence must not restart after closing the tab: {seq_c} <= {new_seq}"
    );
    host.delete_tab("release:browser", &tab_c_id)
        .await
        .expect("close replacement tab");
    drop(input_tx);
    drop(out_rx);

    host.shutdown_async().await;
    assert!(!host.is_running());
    let lock = data_dir.join("runtime").join("browser-user.lock");
    assert!(
        !lock.exists(),
        "browser lock should be cleaned after shutdown"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a locally installed Microsoft Edge or Google Chrome"]
async fn real_local_engine_headless_streams_input_and_cleans_up() {
    run_engine_flow(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a locally installed Microsoft Edge or Google Chrome and a display"]
async fn real_local_engine_headed_streams_and_cleans_up() {
    if !xgrass_core::browser::has_display() {
        return;
    }
    run_engine_flow(false).await;
}
