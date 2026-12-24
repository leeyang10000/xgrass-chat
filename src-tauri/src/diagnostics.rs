//! Development-only structured diagnostics for startup/session restore.
//!
//! Records only small fixed tokens, booleans, numbers and system error codes.
//! Arbitrary strings (URLs, emails, tokens, raw keychain values) are rejected
//! by the sanitizer so a caller mistake cannot leak credentials to the log.

use serde_json::{Map, Value};
use tauri::Manager as _;

fn safe_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | ':'))
}

fn sensitive_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    [
        "token",
        "secret",
        "password",
        "email",
        "authorization",
        "cookie",
        "server_url",
        "url",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn sanitize(value: &Value, depth: usize) -> Value {
    if depth > 4 {
        return Value::String("redacted".into());
    }
    match value {
        Value::Null => Value::Null,
        Value::Bool(flag) => Value::Bool(*flag),
        Value::Number(number) if number.is_i64() || number.is_u64() => {
            Value::Number(number.clone())
        }
        Value::String(text) if safe_token(text) => Value::String(text.clone()),
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, item) in map.iter().take(32) {
                if !safe_token(key) || sensitive_key(key) {
                    continue;
                }
                out.insert(key.clone(), sanitize(item, depth + 1));
            }
            Value::Object(out)
        }
        _ => Value::String("redacted".into()),
    }
}

pub fn log_session_event(app: &tauri::AppHandle, event: &Value) {
    if !tauri::is_dev() {
        return;
    }
    let Ok(dir) = app.path().app_config_dir() else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let record = serde_json::json!({
        "ts": chrono::Local::now().to_rfc3339(),
        "pid": std::process::id(),
        "platform": "tauri",
        "event": sanitize(event, 0),
    });
    let path = dir.join("session-diag.log");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        use std::io::Write as _;
        let _ = writeln!(file, "{record}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizer_keeps_fixed_tokens_and_redacts_sensitive_strings() {
        let value = serde_json::json!({
            "op": "tauri-1",
            "stage": "me",
            "status": 401,
            "ok": true,
            "server": "https://chat.example.com",
            "email": "a@b.c",
            "token": "xs_secret-token_123",
        });
        let clean = sanitize(&value, 0);
        assert_eq!(clean["op"], "tauri-1");
        assert_eq!(clean["status"], 401);
        assert_eq!(clean["ok"], true);
        assert_eq!(clean["server"], "redacted");
        assert_eq!(clean["email"], Value::Null);
        assert_eq!(clean["token"], Value::Null);
        assert_eq!(
            sanitize(&serde_json::json!("http://127.0.0.1:3100"), 0),
            "redacted"
        );
    }
}
