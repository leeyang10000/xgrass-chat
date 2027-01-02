//! Private harness -> Tauri preview control pipe.
//!
//! The harness only sends window target/clear metadata (never pixels) over a
//! per-process named pipe (Windows) or unix socket (macOS/Linux) created by
//! the Tauri host. Without `XGRASS_CUA_PREVIEW_PIPE` every call is a no-op.

use std::sync::OnceLock;

use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

static SENDER: OnceLock<Option<mpsc::UnboundedSender<String>>> = OnceLock::new();

fn sender() -> &'static Option<mpsc::UnboundedSender<String>> {
    SENDER.get_or_init(|| {
        let path = std::env::var("XGRASS_CUA_PREVIEW_PIPE").ok()?;
        let path = path.trim().to_string();
        if path.is_empty() {
            return None;
        }
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        tokio::spawn(async move {
            let mut pending: Option<String> = None;
            loop {
                let mut stream = loop {
                    match connect(&path).await {
                        Ok(stream) => break stream,
                        Err(_) => {
                            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                        }
                    }
                };
                loop {
                    let line = match pending.take() {
                        Some(line) => line,
                        None => match rx.recv().await {
                            Some(line) => line,
                            None => return,
                        },
                    };
                    if stream.write_all(line.as_bytes()).await.is_err()
                        || stream.write_all(b"\n").await.is_err()
                        || stream.flush().await.is_err()
                    {
                        pending = Some(line);
                        break;
                    }
                }
            }
        });
        Some(tx)
    })
}

#[cfg(windows)]
async fn connect(path: &str) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    tokio::net::windows::named_pipe::ClientOptions::new().open(path)
}

#[cfg(unix)]
async fn connect(path: &str) -> std::io::Result<tokio::net::UnixStream> {
    tokio::net::UnixStream::connect(path).await
}

#[cfg(not(any(windows, unix)))]
async fn connect(_path: &str) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "preview control pipe is unsupported",
    ))
}

pub fn send_preview_event(value: Value) {
    if let Some(sender) = sender() {
        let _ = sender.send(value.to_string());
    }
}

pub fn preview_target_event(
    task_id: i64,
    task_name: &str,
    window_id: &str,
    app_name: &str,
) -> Value {
    json!({
        "event": "target",
        "taskId": task_id,
        "taskName": task_name,
        "windowId": window_id,
        "appName": app_name,
    })
}

pub fn preview_clear_event(task_id: Option<i64>, reason: &str) -> Value {
    json!({
        "event": "clear",
        "taskId": task_id,
        "reason": reason,
    })
}

pub fn preview_pointer_event(task_id: i64, window_id: &str, cursor: &Value, rect: &Value) -> Value {
    json!({
        "event": "pointer",
        "taskId": task_id,
        "windowId": window_id,
        "cursor": cursor,
        "rect": rect,
    })
}

fn jsonl_window_id(value: &Value) -> Option<String> {
    let window = value.get("windowId")?;
    let id = window
        .as_str()
        .map(str::to_string)
        .or_else(|| window.as_i64().map(|n| n.to_string()))
        .or_else(|| window.as_u64().map(|n| n.to_string()))?;
    let id = id.trim().to_string();
    if id.is_empty() {
        None
    } else {
        Some(id)
    }
}

/// One JSONL line from the isolated CUA animator plugin.
#[derive(Debug)]
pub enum PreviewJsonl {
    Target {
        window_id: String,
        app_name: String,
    },
    Pointer {
        window_id: String,
        cursor: Value,
        rect: Value,
    },
}

pub fn parse_preview_jsonl(value: &Value) -> Option<PreviewJsonl> {
    match value.get("event").and_then(Value::as_str) {
        Some("target") => {
            let window_id = jsonl_window_id(value)?;
            let app_name = value
                .get("appName")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            Some(PreviewJsonl::Target {
                window_id,
                app_name,
            })
        }
        Some("pointer") => {
            let window_id = jsonl_window_id(value)?;
            Some(PreviewJsonl::Pointer {
                window_id,
                cursor: value.get("cursor").cloned().unwrap_or(Value::Null),
                rect: value.get("rect").cloned().unwrap_or(Value::Null),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_event_keeps_null_cursor_for_clear() {
        let value = preview_pointer_event(7, "42", &Value::Null, &Value::Null);
        assert_eq!(value["event"], "pointer");
        assert_eq!(value["taskId"], 7);
        assert_eq!(value["windowId"], "42");
        assert!(value["cursor"].is_null());
    }

    #[test]
    fn parse_target_and_pointer_jsonl() {
        let target = serde_json::json!({
            "event": "target",
            "windowId": 99,
            "appName": "Notepad"
        });
        match parse_preview_jsonl(&target) {
            Some(PreviewJsonl::Target {
                window_id,
                app_name,
            }) => {
                assert_eq!(window_id, "99");
                assert_eq!(app_name, "Notepad");
            }
            other => panic!("expected target, got {other:?}"),
        }
        let pointer = serde_json::json!({
            "event": "pointer",
            "windowId": "99",
            "cursor": { "sequence": 1, "x": 10, "y": 20 },
            "rect": { "width": 800, "height": 600 }
        });
        match parse_preview_jsonl(&pointer) {
            Some(PreviewJsonl::Pointer {
                window_id,
                cursor,
                rect,
            }) => {
                assert_eq!(window_id, "99");
                assert_eq!(cursor["sequence"], 1);
                assert_eq!(rect["width"], 800);
            }
            other => panic!("expected pointer, got {other:?}"),
        }
    }
}
