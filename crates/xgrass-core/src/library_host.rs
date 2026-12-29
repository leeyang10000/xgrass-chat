//! Host Library bridge: read-only delivered artifact catalog for the current
//! workspace. Knowledge-base document management lives in the separate
//! Knowledge app host (`knowledge_host.rs`).
//!
//! All HTTP routes for the built-in Library app funnel into [`LibraryHost`].
//! The host also provides the `library` host MCP server whose only tool is
//! `focus({artifactId?, taskId?})`: workers can ask the host UI to show a
//! delivered file or its source task, never read file contents or tokens.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use serde_json::{json, Value};
use xgrass_app::{AppError, AppKey, AppLibraryHost, LibraryHostRequest};
use xgrass_harness::llm::ToolSchema;
use xgrass_harness::tool::{DynamicTools, Tool, ToolContext, ToolOutcome};

use crate::artifacts::{ArtifactError, ArtifactFilter, ArtifactStore};

pub(crate) struct LibraryHost {
    artifacts: RwLock<Option<Result<Arc<ArtifactStore>, String>>>,
    workdir: RwLock<PathBuf>,
}

impl LibraryHost {
    pub(crate) fn new(artifacts: Result<Arc<ArtifactStore>, String>, workdir: PathBuf) -> Self {
        Self {
            artifacts: RwLock::new(Some(artifacts)),
            workdir: RwLock::new(workdir),
        }
    }

    pub(crate) fn set_artifacts(
        &self,
        artifacts: Option<Arc<ArtifactStore>>,
        error: Option<String>,
    ) {
        *self.artifacts.write().expect("library artifacts lock") =
            artifacts.map(Ok).or_else(|| {
                Some(Err(
                    error.unwrap_or_else(|| "artifact catalog unavailable".into())
                ))
            });
    }

    pub(crate) fn set_workdir(&self, workdir: &Path) {
        *self.workdir.write().expect("library workdir lock") = workdir.to_path_buf();
    }

    fn artifacts(&self) -> Result<Arc<ArtifactStore>, AppError> {
        let guard = self.artifacts.read().expect("library artifacts lock");
        match guard.as_ref() {
            Some(Ok(store)) => Ok(store.clone()),
            Some(Err(error)) => Err(AppError::new(
                xgrass_app::codes::SERVICE_FAILED,
                format!("artifact catalog unavailable: {error}"),
            )),
            None => Err(AppError::new(
                xgrass_app::codes::SERVICE_FAILED,
                "artifact catalog unavailable",
            )),
        }
    }

    fn workdir(&self) -> PathBuf {
        self.workdir.read().expect("library workdir lock").clone()
    }

    async fn dispatch(&self, request: LibraryHostRequest) -> Result<Value, AppError> {
        let path = request.path.trim();
        let (method, rest) = path.split_once(' ').unwrap_or(("GET", path));
        let segments: Vec<&str> = rest
            .trim()
            .trim_start_matches('/')
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect();
        let query = |key: &str| -> Option<&str> {
            request
                .query
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.as_str())
        };
        match (method, segments.as_slice()) {
            ("GET", ["artifacts"]) => {
                let store = self.artifacts()?;
                let offset = parse_u64(query("offset"), 0)?;
                let limit = parse_u64(query("limit"), 20)?;
                let task_id = match query("taskId").or_else(|| query("task_id")) {
                    Some(raw) if !raw.trim().is_empty() => {
                        Some(raw.trim().parse::<i64>().map_err(|_| {
                            AppError::new(
                                xgrass_app::codes::VALIDATION,
                                "taskId must be an integer",
                            )
                        })?)
                    }
                    _ => None,
                };
                let filter = ArtifactFilter {
                    task_id,
                    search: query("search")
                        .or_else(|| query("q"))
                        .unwrap_or("")
                        .to_string(),
                    kind: query("kind").unwrap_or("").to_string(),
                    since: query("since").unwrap_or("").to_string(),
                    offset,
                    limit,
                };
                let workdir = self.workdir();
                run_blocking(move || {
                    // Backfill once per workspace before listing so historical
                    // reports show up alongside new deliveries.
                    store.backfill_workspace(&workdir);
                    store
                        .list_filtered(&workdir, &filter)
                        .map_err(artifact_to_app)
                })
                .await
            }
            ("GET", ["artifacts", id, "preview"]) => {
                let store = self.artifacts()?;
                let workdir = self.workdir();
                let id = id.to_string();
                run_blocking(move || store.preview(&workdir, &id).map_err(artifact_to_app)).await
            }
            ("GET", ["artifacts", id, "download"]) => {
                let store = self.artifacts()?;
                let workdir = self.workdir();
                let id = id.to_string();
                run_blocking(move || store.download(&workdir, &id).map_err(artifact_to_app)).await
            }
            ("POST", ["artifacts", id, "reveal"]) => {
                let store = self.artifacts()?;
                let workdir = self.workdir();
                let id = id.to_string();
                run_blocking(move || {
                    let (_relative, absolute, _info) = store
                        .resolve_artifact(&workdir, &id)
                        .map_err(artifact_to_app)?;
                    crate::chat::reveal_in_file_manager(&absolute).map_err(|error| {
                        AppError::new(xgrass_app::codes::SERVICE_FAILED, error)
                    })?;
                    Ok(json!({ "ok": true }))
                })
                .await
            }
            _ => Err(AppError::new(
                xgrass_app::codes::NOT_FOUND,
                "library route not found",
            )),
        }
    }
}

impl AppLibraryHost for LibraryHost {
    fn handle<'a>(
        &'a self,
        _app_key: &'a str,
        request: LibraryHostRequest,
    ) -> Pin<Box<dyn Future<Output = Result<Value, AppError>> + Send + 'a>> {
        Box::pin(self.dispatch(request))
    }
}

async fn run_blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, AppError> + Send + 'static,
) -> Result<T, AppError> {
    tokio::task::spawn_blocking(work).await.map_err(|error| {
        AppError::new(
            xgrass_app::codes::SERVICE_FAILED,
            format!("library operation failed: {error}"),
        )
    })?
}

fn parse_u64(raw: Option<&str>, default: u64) -> Result<u64, AppError> {
    match raw.map(str::trim) {
        None | Some("") => Ok(default),
        Some(value) => value.parse::<u64>().map_err(|_| {
            AppError::new(
                xgrass_app::codes::VALIDATION,
                format!("invalid integer query value {value:?}"),
            )
        }),
    }
}

pub(crate) fn artifact_to_app(error: ArtifactError) -> AppError {
    let code = match error.code.as_str() {
        "PATH_ESCAPE" => xgrass_app::codes::PATH_ESCAPE,
        "NOT_FOUND" | "ARTIFACT_MISSING" => xgrass_app::codes::NOT_FOUND,
        "WORKSPACE_UNAVAILABLE" => xgrass_app::codes::CONFLICT,
        "ARTIFACT_TOO_LARGE" => xgrass_app::codes::PAYLOAD_TOO_LARGE,
        "ARTIFACT_READ_FAILED" | "ARTIFACT_DB_FAILED" | "ARTIFACT_INIT_FAILED" => {
            xgrass_app::codes::SERVICE_FAILED
        }
        _ => xgrass_app::codes::VALIDATION,
    };
    AppError::new(code, error.message)
}

// ---------------------------------------------------------------------------
// Library host MCP provider: focus only

pub(crate) struct LibraryMcpProvider {
    pub(crate) manager: Arc<xgrass_app::AppManager>,
    pub(crate) app_key: AppKey,
    pub(crate) server: String,
}

impl LibraryMcpProvider {
    pub(crate) fn tool_names(&self) -> Vec<String> {
        vec![format!("mcp__{}__focus", self.server)]
    }
}

impl DynamicTools for LibraryMcpProvider {
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        vec![Arc::new(LibraryFocusTool {
            manager: self.manager.clone(),
            app_key: self.app_key.clone(),
            server: self.server.clone(),
        })]
    }
}

struct LibraryFocusTool {
    manager: Arc<xgrass_app::AppManager>,
    app_key: AppKey,
    server: String,
}

#[async_trait]
impl Tool for LibraryFocusTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            format!("mcp__{}__focus", self.server),
            "Show the Library panel and optionally focus one delivered artifact or source task. Display only: it never returns file contents, artifact listings or access tokens.",
            json!({
                "type": "object",
                "properties": {
                    "artifactId": {
                        "type": "string",
                        "description": "Opaque delivered-artifact id to select; omit to just bring the Library panel forward."
                    },
                    "taskId": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "Source task id to filter the Library by."
                    }
                },
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let name = format!("mcp__{}__focus", self.server);
        let Some(object) = args.as_object() else {
            return ToolOutcome::failure(&name, "INVALID_ARGUMENTS", "arguments must be an object");
        };
        if let Some(unknown) = object
            .keys()
            .find(|key| key.as_str() != "artifactId" && key.as_str() != "taskId")
        {
            return ToolOutcome::failure(
                &name,
                "INVALID_ARGUMENTS",
                format!("unknown argument {unknown:?}"),
            );
        }
        let artifact_id = match object.get("artifactId") {
            None | Some(Value::Null) => None,
            Some(Value::String(value)) if !value.trim().is_empty() && value.len() <= 160 => {
                Some(value.trim().to_string())
            }
            Some(_) => {
                return ToolOutcome::failure(
                    &name,
                    "INVALID_ARGUMENTS",
                    "artifactId must be a non-empty string",
                )
            }
        };
        let task_id = match object.get("taskId") {
            None | Some(Value::Null) => None,
            Some(value) => match value.as_i64() {
                Some(id) if id > 0 => Some(id),
                _ => {
                    return ToolOutcome::failure(
                        &name,
                        "INVALID_ARGUMENTS",
                        "taskId must be a positive integer",
                    )
                }
            },
        };
        let (kind, id) = if let Some(artifact) = artifact_id {
            ("artifact", artifact)
        } else if let Some(task) = task_id {
            ("task", task.to_string())
        } else {
            ("app", String::new())
        };
        match self.manager.publish_focus(&self.app_key, kind, &id) {
            Ok(seq) => ToolOutcome::success(format!(
                "Library focus requested (seq {seq}){}",
                if id.is_empty() {
                    String::new()
                } else {
                    format!(" for {kind} {id}")
                }
            )),
            Err(error) => ToolOutcome::failure(&name, error.code, error.message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artifacts::ArtifactStore;
    use xgrass_app::{AppConfig, AppManager};

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xgrass-library-{label}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn library_host_lists_filters_previews_and_downloads_artifacts() {
        let root = temp_dir("ops");
        let work = root.join("work");
        std::fs::create_dir_all(work.join("tasks/1")).unwrap();
        std::fs::write(work.join("tasks/1/report.md"), "# Report\n\nAlpha").unwrap();
        let store = Arc::new(ArtifactStore::open(&root.join("data")).unwrap());
        let meta = crate::artifacts::ArtifactDeliveryMeta {
            title: "Quarterly report".into(),
            source: "汇总季度数据".into(),
            delivered_at: Some(1_700_000_000_000),
        };
        store.record_delivery_with_meta(
            &work,
            &work.join("tasks/1"),
            7,
            "s1",
            "delivery-1",
            &[json!({ "path": "tasks/1/report.md", "description": "最终报告" })],
            &meta,
        );
        let host = Arc::new(LibraryHost::new(Ok(store), work.clone()));
        let listed = host
            .dispatch(LibraryHostRequest {
                path: "GET artifacts".into(),
                query: vec![
                    ("offset".into(), "0".into()),
                    ("limit".into(), "20".into()),
                    ("search".into(), "季度".into()),
                ],
                body: Value::Null,
            })
            .await
            .unwrap();
        assert_eq!(listed["total"], 1);
        assert_eq!(listed["items"][0]["filename"], "report.md");
        assert_eq!(listed["items"][0]["type"], "MD");
        assert_eq!(listed["items"][0]["title"], "Quarterly report");
        assert_eq!(listed["items"][0]["taskId"], 7);
        let id = listed["items"][0]["id"].as_str().unwrap().to_string();
        let preview = host
            .dispatch(LibraryHostRequest {
                path: format!("GET artifacts/{id}/preview"),
                query: vec![],
                body: Value::Null,
            })
            .await
            .unwrap();
        assert_eq!(preview["currentFile"], true);
        assert_eq!(preview["deliveries"].as_array().unwrap().len(), 1);
        assert_eq!(preview["text"], "# Report\n\nAlpha");
        let download = host
            .dispatch(LibraryHostRequest {
                path: format!("GET artifacts/{id}/download"),
                query: vec![],
                body: Value::Null,
            })
            .await
            .unwrap();
        assert_eq!(download["filename"], "report.md");
        let reveal_missing = host
            .dispatch(LibraryHostRequest {
                path: "POST artifacts/missing-id/reveal".into(),
                query: vec![],
                body: Value::Null,
            })
            .await
            .unwrap_err();
        assert_eq!(reveal_missing.code, xgrass_app::codes::NOT_FOUND);
        // Missing file is reported as missing rather than an index failure.
        std::fs::remove_file(work.join("tasks/1/report.md")).unwrap();
        let missing = host
            .dispatch(LibraryHostRequest {
                path: format!("GET artifacts/{id}/preview"),
                query: vec![],
                body: Value::Null,
            })
            .await
            .unwrap();
        assert_eq!(missing["status"], "missing");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn focus_tool_schema_is_focus_only() {
        let root = temp_dir("focus");
        let manager = Arc::new(
            AppManager::new(AppConfig::new(root.join("apps"), root.join("work"))).unwrap(),
        );
        let provider = LibraryMcpProvider {
            manager,
            app_key: AppKey::release("library"),
            server: "app-library-library".into(),
        };
        assert_eq!(
            provider.tool_names(),
            vec!["mcp__app-library-library__focus".to_string()]
        );
        let tools = provider.tools();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].schema().name, "mcp__app-library-library__focus");
        assert!(tools[0].schema().parameters["properties"]["artifactId"].is_object());
        let _ = std::fs::remove_dir_all(root);
    }
}
