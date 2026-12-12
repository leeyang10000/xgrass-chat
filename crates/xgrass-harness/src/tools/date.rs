//! `date` tool: report the machine's current local and UTC time.

use async_trait::async_trait;
use chrono::{Local, SecondsFormat, Utc};
use serde_json::{json, Value};

use crate::llm::ToolSchema;
use crate::tool::{Tool, ToolContext, ToolOutcome};

/// `date` tool.
pub struct DateTool;

#[async_trait]
impl Tool for DateTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "date",
            "Return the machine's current local and UTC time. Use it instead of guessing the clock or today's date.",
            json!({
                "type": "object",
                "properties": {}
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
        let now = Local::now();
        let value = json!({
            "local": now.to_rfc3339_opts(SecondsFormat::Secs, false),
            "utc": now
                .with_timezone(&Utc)
                .to_rfc3339_opts(SecondsFormat::Secs, true),
            "offset": now.format("%z").to_string(),
            "weekday": now.format("%A").to_string(),
            "unix": now.timestamp(),
        });
        ToolOutcome::success(serde_json::to_string_pretty(&value).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{StdHostFs, StdHostShell};
    use std::sync::Arc;

    fn ctx() -> ToolContext {
        let root = std::env::temp_dir();
        ToolContext {
            call_id: "c".into(),
            cwd: root.clone(),
            host: Arc::new(StdHostFs::new(&root)),
            shell: Arc::new(StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        }
    }

    #[tokio::test]
    async fn reports_local_utc_and_unix_time() {
        let outcome = DateTool.execute(&ctx(), json!({})).await;
        assert!(outcome.error.is_none(), "{:?}", outcome.error);
        let value: Value = serde_json::from_str(outcome.content[0].as_text().unwrap()).unwrap();
        assert!(value["local"].as_str().unwrap().contains('T'));
        assert!(value["utc"].as_str().unwrap().ends_with('Z'));
        let offset = value["offset"].as_str().unwrap();
        assert!(
            offset.starts_with('+') || offset.starts_with('-'),
            "{offset}"
        );
        assert!(!value["weekday"].as_str().unwrap().is_empty());
        let unix = value["unix"].as_i64().unwrap();
        let now = Utc::now().timestamp();
        assert!((now - unix).abs() < 60, "unix {unix} should be near {now}");
    }
}
