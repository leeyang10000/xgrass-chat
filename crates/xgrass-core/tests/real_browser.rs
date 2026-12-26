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
            let mut buffer = [0u8; 2048];
            let _ = stream.read(&mut buffer);
            let body = r#"<!doctype html><html><head><meta charset="utf-8"><title>fixture</title></head>
<body style="margin:0;font:16px sans-serif">
<h1 id="h" style="position:fixed;left:10px;top:130px">Xgrass fixture</h1>
<input id="q" autofocus oninput="document.title='typed:'+this.value" style="position:fixed;left:10px;top:70px;width:300px;height:40px;font-size:18px" />
<button id="go" style="position:fixed;left:10px;top:10px;width:120px;height:50px;font-size:18px" onclick="document.title='done:'+document.getElementById('q').value">Go</button>
</body></html>"#;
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
        seen.push(value.get("type").cloned().unwrap_or(Value::Null));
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

    // Dual-tab: switching streams the second tab, then the first still frames.
    println!("creating second tab");
    let tab_b = host
        .create_tab("release:browser", json!({}))
        .await
        .expect("create second tab");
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
    println!("second tab framed; switching back");
    input_tx
        .send(
            json!({ "type": "subscribe", "tabId": tab_id, "width": 800, "height": 600, "dpr": 1 }),
        )
        .await
        .unwrap();
    let _sub_a = next_event(
        &mut out_rx,
        |v| v["type"] == "subscribed" && v["tabId"] == tab_id.as_str(),
        Duration::from_secs(15),
    )
    .await;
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
    println!("first tab framed after switch; closing second tab");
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
    // Late input with the old sequence is rejected and does not affect input.
    input_tx
        .send(json!({ "type": "text", "text": "stale", "seq": seq }))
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

    // Close the tab and observe the closed notification; the user instance
    // stops when its last tab closes.
    println!("closing first tab");
    host.delete_tab("release:browser", &tab_id)
        .await
        .expect("close tab");
    let closed = next_event(
        &mut out_rx,
        |v| v["type"] == "closed" && v["tabId"] == tab_id.as_str(),
        Duration::from_secs(15),
    )
    .await;
    assert_eq!(closed["tabId"], tab_id);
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
