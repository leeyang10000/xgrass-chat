//! Worker-only `app` tool: lets a worker scaffold, install, inspect, run,
//! stop, export and uninstall apps through the shell-owned backend instead of
//! writing a release root with a shell command.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::llm::ToolSchema;
use crate::tool::{Tool, ToolContext, ToolOutcome};

/// Shell-provided app operations. `xgrass-app` itself does not depend on this
/// harness; core implements the trait over the app manager and workspace host.
#[async_trait]
pub trait AppBackend: Send + Sync {
    async fn scaffold(&self, args: &Value) -> Result<Value, String>;
    async fn install(&self, args: &Value) -> Result<Value, String>;
    async fn list(&self) -> Result<Value, String>;
    async fn get(&self, key: &str) -> Result<Value, String>;
    async fn start(&self, key: &str) -> Result<Value, String>;
    async fn open(&self, key: &str) -> Result<Value, String>;
    async fn stop(&self, key: &str) -> Result<Value, String>;
    async fn export(&self, args: &Value) -> Result<Value, String>;
    async fn uninstall(&self, args: &Value) -> Result<Value, String>;
}

pub struct AppTool {
    backend: Arc<dyn AppBackend>,
}

impl AppTool {
    pub fn new(backend: Arc<dyn AppBackend>) -> Self {
        Self { backend }
    }
}

fn require_str<'a>(args: &'a Value, field: &str, tool: &str) -> Result<&'a str, ToolOutcome> {
    args.get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            ToolOutcome::failure(
                tool,
                "INVALID_ARGUMENTS",
                format!("missing {field}; see the app tool schema"),
            )
        })
}

#[async_trait]
impl Tool for AppTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "app",
            "Manage Xgrass apps without shell file writes. Actions: scaffold creates a dev static app under this task (`id`); install installs an app directory from this task workspace (`source`, matching its manifest `channel`, optional `replace`); list/get show visible apps (`key` is `release:{id}` or `dev:{taskId}:{id}`); start/stop run or stop an app's services; open starts the app if needed and requests the host UI to show it (it does not claim the UI has rendered); running apps expose their MCP servers and skills starting on the next worker turn, not this one; export writes a zip containing only app/ to `target`; uninstall removes the app (`purgeData=true` also irreversibly deletes data/). Dev apps are visible only inside their own task; release apps are visible to every task.",
            json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["scaffold", "install", "list", "get", "start", "open", "stop", "export", "uninstall"],
                        "description": "Operation to perform."
                    },
                    "id": {
                        "type": "string",
                        "description": "scaffold only: lowercase app id ([a-z0-9][a-z0-9_-]{0,63}). Creates tasks/{taskId}/apps/{id}/app with a dev manifest and static UI."
                    },
                    "key": {
                        "type": "string",
                        "description": "get/start/open/stop/export/uninstall: stable app key, release:{id} or dev:{taskId}:{id}."
                    },
                    "source": {
                        "type": "string",
                        "description": "install: directory inside this task workspace containing app/app.json (for example tasks/{taskId}/apps/{id}). The manifest channel decides the install target."
                    },
                    "target": {
                        "type": "string",
                        "description": "export: zip path inside the workspace. Refused inside the app's own directory."
                    },
                    "replace": {
                        "type": "boolean",
                        "description": "install: replace an existing app with the same id after stopping it. Default false (existing apps are refused)."
                    },
                    "purgeData": {
                        "type": "boolean",
                        "description": "uninstall: also delete data/. Default false (data/ is kept for a restore). true is irreversible."
                    }
                },
                "required": ["action"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let action = match require_str(&args, "action", "app") {
            Ok(action) => action.to_string(),
            Err(outcome) => return outcome,
        };
        let result = match action.as_str() {
            "scaffold" => match require_str(&args, "id", "app") {
                Ok(_) => self.backend.scaffold(&args).await,
                Err(outcome) => return outcome,
            },
            "install" => match require_str(&args, "source", "app") {
                Ok(_) => self.backend.install(&args).await,
                Err(outcome) => return outcome,
            },
            "list" => self.backend.list().await,
            "get" => match require_str(&args, "key", "app") {
                Ok(key) => self.backend.get(key).await,
                Err(outcome) => return outcome,
            },
            "start" => match require_str(&args, "key", "app") {
                Ok(key) => self.backend.start(key).await,
                Err(outcome) => return outcome,
            },
            "open" => match require_str(&args, "key", "app") {
                Ok(key) => self.backend.open(key).await,
                Err(outcome) => return outcome,
            },
            "stop" => match require_str(&args, "key", "app") {
                Ok(key) => self.backend.stop(key).await,
                Err(outcome) => return outcome,
            },
            "export" => match (require_str(&args, "key", "app"), require_str(&args, "target", "app")) {
                (Ok(_), Ok(_)) => self.backend.export(&args).await,
                (Err(outcome), _) | (_, Err(outcome)) => return outcome,
            },
            "uninstall" => match require_str(&args, "key", "app") {
                Ok(_) => self.backend.uninstall(&args).await,
                Err(outcome) => return outcome,
            },
            other => {
                return ToolOutcome::failure(
                    "app",
                    "INVALID_ARGUMENTS",
                    format!(
                        "unknown action {other:?}; expected scaffold, install, list, get, start, open, stop, export or uninstall"
                    ),
                )
            }
        };
        match result {
            Ok(value) => ToolOutcome::success(
                serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into()),
            ),
            Err(message) => ToolOutcome::failure("app", "APP_FAILED", message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{StdHostFs, StdHostShell};
    use std::sync::Mutex;

    #[derive(Default)]
    struct StubBackend {
        calls: Mutex<Vec<(String, Value)>>,
        fail: bool,
    }

    impl StubBackend {
        fn record(&self, action: &str, args: &Value) -> Result<Value, String> {
            self.calls
                .lock()
                .unwrap()
                .push((action.to_string(), args.clone()));
            if self.fail {
                Err("not_found: app release:missing is not installed".into())
            } else {
                Ok(json!({ "action": action, "ok": true }))
            }
        }
    }

    #[async_trait]
    impl AppBackend for StubBackend {
        async fn scaffold(&self, args: &Value) -> Result<Value, String> {
            self.record("scaffold", args)
        }
        async fn install(&self, args: &Value) -> Result<Value, String> {
            self.record("install", args)
        }
        async fn list(&self) -> Result<Value, String> {
            self.record("list", &json!({}))
        }
        async fn get(&self, key: &str) -> Result<Value, String> {
            self.record("get", &json!({ "key": key }))
        }
        async fn start(&self, key: &str) -> Result<Value, String> {
            self.record("start", &json!({ "key": key }))
        }
        async fn open(&self, key: &str) -> Result<Value, String> {
            self.record("open", &json!({ "key": key }))
        }
        async fn stop(&self, key: &str) -> Result<Value, String> {
            self.record("stop", &json!({ "key": key }))
        }
        async fn export(&self, args: &Value) -> Result<Value, String> {
            self.record("export", args)
        }
        async fn uninstall(&self, args: &Value) -> Result<Value, String> {
            self.record("uninstall", args)
        }
    }

    fn ctx() -> ToolContext {
        let root = std::env::temp_dir();
        ToolContext {
            call_id: "c1".into(),
            cwd: root.clone(),
            host: Arc::new(StdHostFs::new(&root)),
            shell: Arc::new(StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        }
    }

    #[test]
    fn schema_lists_every_action_and_flags() {
        let tool = AppTool::new(Arc::new(StubBackend::default()));
        let schema = tool.schema();
        assert_eq!(schema.name, "app");
        let actions = schema.parameters["properties"]["action"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            actions,
            vec![
                "scaffold",
                "install",
                "list",
                "get",
                "start",
                "open",
                "stop",
                "export",
                "uninstall"
            ]
        );
        assert!(schema.parameters["properties"].get("purgeData").is_some());
        assert_eq!(schema.parameters["additionalProperties"], false);
    }

    #[tokio::test]
    async fn routes_actions_and_validates_required_arguments() {
        let backend = Arc::new(StubBackend::default());
        let tool = AppTool::new(backend.clone());
        let ctx = ctx();

        let outcome = tool
            .execute(&ctx, json!({ "action": "scaffold", "id": "demo" }))
            .await;
        assert!(!outcome.is_error);

        let outcome = tool
            .execute(&ctx, json!({ "action": "install", "source": "apps/demo" }))
            .await;
        assert!(!outcome.is_error);

        let outcome = tool.execute(&ctx, json!({ "action": "list" })).await;
        assert!(!outcome.is_error);

        let outcome = tool
            .execute(&ctx, json!({ "action": "get", "key": "release:demo" }))
            .await;
        assert!(!outcome.is_error);

        let outcome = tool
            .execute(&ctx, json!({ "action": "start", "key": "release:demo" }))
            .await;
        assert!(!outcome.is_error);

        let outcome = tool
            .execute(&ctx, json!({ "action": "open", "key": "release:demo" }))
            .await;
        assert!(!outcome.is_error);

        let outcome = tool
            .execute(&ctx, json!({ "action": "stop", "key": "release:demo" }))
            .await;
        assert!(!outcome.is_error);

        let outcome = tool
            .execute(
                &ctx,
                json!({ "action": "export", "key": "release:demo", "target": "out/demo.zip" }),
            )
            .await;
        assert!(!outcome.is_error);

        let outcome = tool
            .execute(
                &ctx,
                json!({ "action": "uninstall", "key": "release:demo", "purgeData": true }),
            )
            .await;
        assert!(!outcome.is_error);

        let calls = backend.calls.lock().unwrap().clone();
        assert_eq!(
            calls
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            vec![
                "scaffold",
                "install",
                "list",
                "get",
                "start",
                "open",
                "stop",
                "export",
                "uninstall"
            ]
        );
        assert_eq!(calls[8].1["purgeData"], true);

        // Missing / invalid arguments never reach the backend.
        let before = backend.calls.lock().unwrap().len();
        for args in [
            json!({ "action": "scaffold" }),
            json!({ "action": "install" }),
            json!({ "action": "get" }),
            json!({ "action": "open" }),
            json!({ "action": "export", "key": "release:demo" }),
            json!({ "action": "uninstall" }),
            json!({ "action": "bogus" }),
            json!({}),
        ] {
            let outcome = tool.execute(&ctx, args.clone()).await;
            assert!(outcome.is_error, "expected error for {args}");
            assert_eq!(outcome.error.unwrap().code, "INVALID_ARGUMENTS");
        }
        assert_eq!(backend.calls.lock().unwrap().len(), before);
    }

    #[tokio::test]
    async fn backend_errors_become_structured_tool_failures() {
        let backend = Arc::new(StubBackend {
            fail: true,
            ..StubBackend::default()
        });
        let tool = AppTool::new(backend);
        let outcome = tool
            .execute(&ctx(), json!({ "action": "get", "key": "release:missing" }))
            .await;
        assert!(outcome.is_error);
        let error = outcome.error.unwrap();
        assert_eq!(error.code, "APP_FAILED");
        assert!(error.reason.unwrap().contains("not_found"));
    }
}
