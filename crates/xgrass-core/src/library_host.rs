//! Host Library bridge: shared knowledge-base management, schema edits,
//! workspace-relative import/reindex and cross-task artifact catalog.
//!
//! All HTTP routes for the built-in Library app funnel into [`LibraryHost`].
//! The host also provides the `library` host MCP server whose only tool is
//! `focus({documentId?})`: workers can ask the host UI to show a document but
//! never read document contents, artifacts or tokens through it.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use serde_json::{json, Value};
use xgrass_app::{AppError, AppKey, AppLibraryHost, LibraryHostRequest};
use xgrass_harness::llm::ToolSchema;
use xgrass_harness::tool::{DynamicTools, Tool, ToolContext, ToolOutcome};

use crate::artifacts::{resolve_workspace_file, ArtifactError, ArtifactStore};
use crate::kb::{IndexFileRequest, KbService};
use xgrass_harness::tools::kb::KbError;

pub(crate) struct LibraryHost {
    kb: RwLock<Option<Arc<KbService>>>,
    kb_error: RwLock<Option<String>>,
    artifacts: MutexSlot,
    workdir: RwLock<PathBuf>,
}

type MutexSlot = std::sync::Mutex<Option<Result<Arc<ArtifactStore>, String>>>;

impl LibraryHost {
    pub(crate) fn new(
        kb: Option<Arc<KbService>>,
        kb_error: Option<String>,
        artifacts: Result<Arc<ArtifactStore>, String>,
        workdir: PathBuf,
    ) -> Self {
        Self {
            kb: RwLock::new(kb),
            kb_error: RwLock::new(kb_error),
            artifacts: std::sync::Mutex::new(Some(artifacts)),
            workdir: RwLock::new(workdir),
        }
    }

    pub(crate) fn set_kb(&self, kb: Option<Arc<KbService>>, error: Option<String>) {
        *self.kb.write().expect("library kb lock") = kb;
        *self.kb_error.write().expect("library kb error lock") = error;
    }

    pub(crate) fn set_workdir(&self, workdir: &Path) {
        *self.workdir.write().expect("library workdir lock") = workdir.to_path_buf();
    }

    pub(crate) fn kb(&self) -> Result<Arc<KbService>, AppError> {
        if let Some(kb) = self.kb.read().expect("library kb lock").clone() {
            return Ok(kb);
        }
        let detail = self
            .kb_error
            .read()
            .expect("library kb error lock")
            .clone()
            .unwrap_or_else(|| "knowledge base is not initialized".to_string());
        Err(AppError::new(
            xgrass_app::codes::SERVICE_FAILED,
            format!("knowledge base unavailable: {detail}"),
        ))
    }

    fn artifacts(&self) -> Result<Arc<ArtifactStore>, AppError> {
        let slot = self.artifacts.lock().expect("library artifacts lock");
        match slot.as_ref() {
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
            ("GET", ["documents"]) => {
                let kit = self.kb()?;
                let offset = parse_u64(query("offset"), 0)?;
                let limit = parse_u64(query("limit"), 10)?;
                run_blocking(move || kit.browse_documents(offset, limit).map_err(kb_to_app)).await
            }
            ("POST", ["search"]) => {
                let kit = self.kb()?;
                let body = request.body;
                run_blocking(move || kit.search(body).map_err(kb_to_app)).await
            }
            ("POST", ["documents"]) => {
                let kb = self.kb()?;
                let object = request.body.as_object().ok_or_else(|| {
                    AppError::new(xgrass_app::codes::VALIDATION, "body must be an object")
                })?;
                let raw_path = object
                    .get("path")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|path| !path.is_empty())
                    .ok_or_else(|| {
                        AppError::new(
                            xgrass_app::codes::VALIDATION,
                            "path must name a workspace-relative file",
                        )
                    })?;
                let name = object
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_string);
                let metadata = object.get("metadata").cloned().unwrap_or_else(|| json!({}));
                let (absolute, relative) = self.resolve_workspace_source(raw_path)?;
                kb.index_file(IndexFileRequest {
                    absolute_path: absolute,
                    requested_name: name,
                    metadata,
                    cancel: None,
                    existing_id: None,
                    source_path: Some(relative),
                })
                .await
                .map_err(kb_to_app)
            }
            ("GET", ["documents", id]) => {
                let kit = self.kb()?;
                let id = id.to_string();
                run_blocking(move || kit.document_by_id(&id).map_err(kb_to_app)).await
            }
            ("GET", ["documents", id, "structure"]) => {
                let kit = self.kb()?;
                let id = id.to_string();
                let part = parse_u64(query("part"), 1)?;
                run_blocking(move || kit.document_structure_by_id(&id, part).map_err(kb_to_app))
                    .await
            }
            ("GET", ["documents", id, "pages"]) => {
                let kit = self.kb()?;
                let id = id.to_string();
                let pages = query("pages").unwrap_or("1").to_string();
                run_blocking(move || kit.page_content_by_id(&id, &pages).map_err(kb_to_app)).await
            }
            ("PATCH", ["documents", id, "metadata"]) => {
                let kit = self.kb()?;
                let id = id.to_string();
                let metadata = request
                    .body
                    .get("metadata")
                    .cloned()
                    .unwrap_or(request.body);
                run_blocking(move || kit.update_metadata_by_id(&id, metadata).map_err(kb_to_app))
                    .await
            }
            ("POST", ["documents", id, "reindex"]) => {
                let kb = self.kb()?;
                let id_owned = id.to_string();
                let lookup = kb.clone();
                let existing =
                    run_blocking(move || lookup.document_by_id(&id_owned).map_err(kb_to_app))
                        .await?;
                let metadata = request.body.get("metadata").cloned().unwrap_or_else(|| {
                    existing
                        .get("metadata")
                        .cloned()
                        .unwrap_or_else(|| json!({}))
                });
                let requested_path = request
                    .body
                    .get("path")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|path| !path.is_empty())
                    .map(str::to_string)
                    .or_else(|| {
                        existing
                            .get("source")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|path| !path.is_empty())
                            .map(str::to_string)
                    });
                let Some(raw_path) = requested_path else {
                    return Err(AppError::new(
                        xgrass_app::codes::UNSUPPORTED,
                        "this record has no readable workspace source; choose a workspace file to reindex",
                    ));
                };
                let (absolute, relative) = self.resolve_workspace_source(&raw_path)?;
                kb.index_file(IndexFileRequest {
                    absolute_path: absolute,
                    requested_name: None,
                    metadata,
                    cancel: None,
                    existing_id: Some(id.to_string()),
                    source_path: Some(relative),
                })
                .await
                .map_err(kb_to_app)
            }
            ("DELETE", ["documents", id]) => {
                let kit = self.kb()?;
                let id = id.to_string();
                run_blocking(move || kit.delete_document_by_id(&id).map_err(kb_to_app)).await
            }
            ("GET", ["schema"]) => {
                let kit = self.kb()?;
                run_blocking(move || kit.metadata_schema().map_err(kb_to_app)).await
            }
            ("PUT", ["schema"]) => {
                let kit = self.kb()?;
                let body = request.body;
                let fields = body.get("fields").cloned().unwrap_or(body.clone());
                let confirmed = body
                    .get("confirm")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                run_blocking(move || {
                    let preview = kit.preview_schema_change(fields.clone()).map_err(kb_to_app)?;
                    let pruned = preview
                        .get("prunedCount")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    if pruned > 0 && !confirmed {
                        return Err(AppError::new(
                            xgrass_app::codes::CONFIRM_REQUIRED,
                            format!(
                                "schema change would prune {pruned} metadata value(s); confirm before saving"
                            ),
                        ));
                    }
                    kit.set_metadata_schema(fields).map_err(kb_to_app)
                })
                .await
            }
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
                let workdir = self.workdir();
                run_blocking(move || {
                    store
                        .list(&workdir, offset, limit, task_id)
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
            _ => Err(AppError::new(
                xgrass_app::codes::NOT_FOUND,
                "library route not found",
            )),
        }
    }

    /// Validate a workspace-relative source and return `(canonical path,
    /// normalized relative path)`. Absolute paths, traversal, symlinks,
    /// junctions, device/UNC paths and missing files are rejected before any
    /// extraction or indexing happens.
    fn resolve_workspace_source(&self, raw: &str) -> Result<(PathBuf, String), AppError> {
        let workdir = self.workdir();
        let canonical_root = std::fs::canonicalize(&workdir).map_err(|error| {
            AppError::new(
                xgrass_app::codes::CONFLICT,
                format!("current workspace is not accessible: {error}"),
            )
        })?;
        let canonical = resolve_workspace_file(&workdir, raw).map_err(artifact_to_app)?;
        let relative = canonical
            .strip_prefix(&canonical_root)
            .map_err(|_| {
                AppError::new(
                    xgrass_app::codes::PATH_ESCAPE,
                    "source escapes the workspace",
                )
            })?
            .components()
            .filter_map(|component| match component {
                std::path::Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("/");
        if relative.is_empty() {
            return Err(AppError::new(
                xgrass_app::codes::PATH_ESCAPE,
                "source must name a file inside the workspace",
            ));
        }
        let kind = crate::kb::DocKind::from_path(&canonical).ok_or_else(|| {
            AppError::new(
                xgrass_app::codes::VALIDATION,
                "unsupported file type; use PDF, Markdown, text, DOCX or PPTX",
            )
        })?;
        let _ = kind;
        let _ = raw;
        Ok((canonical, relative))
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

fn kb_to_app(error: KbError) -> AppError {
    let code = match error.code.as_str() {
        "NOT_FOUND" | "DOCUMENT_NOT_FOUND" | "DOCUMENT_READ_FAILED" => xgrass_app::codes::NOT_FOUND,
        "INVALID_INPUT" | "INVALID_ARGUMENTS" => xgrass_app::codes::VALIDATION,
        "DOCUMENT_EXTRACT_FAILED" | "EXTRACT_FAILED" | "RUNTIME_UNAVAILABLE" | "SUMMARY_FAILED" => {
            xgrass_app::codes::EXTRACT_FAILED
        }
        other => other,
    };
    AppError::new(code, error.message)
}

fn artifact_to_app(error: ArtifactError) -> AppError {
    let code = match error.code.as_str() {
        "PATH_ESCAPE" => xgrass_app::codes::PATH_ESCAPE,
        "NOT_FOUND" | "ARTIFACT_MISSING" => xgrass_app::codes::NOT_FOUND,
        "WORKSPACE_UNAVAILABLE" => xgrass_app::codes::CONFLICT,
        "ARTIFACT_READ_FAILED" | "ARTIFACT_DB_FAILED" | "ARTIFACT_INIT_FAILED" => {
            xgrass_app::codes::SERVICE_FAILED
        }
        _ => xgrass_app::codes::VALIDATION,
    };
    AppError::new(code, error.message)
}

// ---------------------------------------------------------------------------
// Library host MCP provider: only `focus`

pub(crate) struct LibraryMcpProvider {
    pub(crate) manager: Arc<xgrass_app::AppManager>,
    pub(crate) app_key: AppKey,
    pub(crate) server: String,
    pub(crate) library: Arc<LibraryHost>,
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
            library: self.library.clone(),
        })]
    }
}

struct LibraryFocusTool {
    manager: Arc<xgrass_app::AppManager>,
    app_key: AppKey,
    server: String,
    library: Arc<LibraryHost>,
}

#[async_trait]
impl Tool for LibraryFocusTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            format!("mcp__{}__focus", self.server),
            "Show the Library panel and optionally focus one document by id. Display only: it never returns document contents, artifact listings or access tokens.",
            json!({
                "type": "object",
                "properties": {
                    "documentId": {
                        "type": "string",
                        "description": "Opaque document id from the library tools; omit to just bring the Library panel forward."
                    }
                },
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let name = format!("mcp__{}__focus", self.server);
        let document_id = args
            .get("documentId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if let Some(id) = document_id {
            let Ok(kb) = self.library.kb() else {
                return ToolOutcome::failure(
                    &name,
                    "KB_UNAVAILABLE",
                    "Library knowledge base is unavailable",
                );
            };
            if let Err(error) = kb.document_by_id(id) {
                return ToolOutcome::failure(&name, "NOT_FOUND", error.message);
            }
        }
        match self
            .manager
            .publish_focus(&self.app_key, "document", document_id.unwrap_or(""))
        {
            Ok(seq) => ToolOutcome::success(format!(
                "Library focus requested (seq {seq}){}",
                document_id
                    .map(|id| format!(" for document {id}"))
                    .unwrap_or_default()
            )),
            Err(error) => ToolOutcome::failure(&name, error.code, error.message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kb::tests_support::KbTestSupport;
    use xgrass_app::{AppChannel, AppConfig, AppManager};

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
    async fn library_host_indexes_searches_updates_schema_and_deletes_by_id() {
        let root = temp_dir("ops");
        let support = KbTestSupport::new(&root.join("data"));
        let kb = Arc::new(support.markdown_service());
        let host = Arc::new(LibraryHost::new(
            Some(kb.clone()),
            None,
            ArtifactStore::open(&root.join("data"))
                .map(Arc::new)
                .map_err(|e| e.to_string()),
            root.clone(),
        ));
        std::fs::write(root.join("guide.md"), "# Guide\n\nAlpha beta gamma.\n").unwrap();
        let created = host
            .dispatch(LibraryHostRequest {
                path: "POST documents".into(),
                query: vec![],
                body: json!({ "path": "guide.md", "metadata": {} }),
            })
            .await
            .unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        assert_eq!(created["name"], "guide.md");
        let listed = host
            .dispatch(LibraryHostRequest {
                path: "GET documents".into(),
                query: vec![("offset".into(), "0".into()), ("limit".into(), "10".into())],
                body: Value::Null,
            })
            .await
            .unwrap();
        assert_eq!(listed["documents"][0]["id"], id);
        let detail = host
            .dispatch(LibraryHostRequest {
                path: format!("GET documents/{id}"),
                query: vec![],
                body: Value::Null,
            })
            .await
            .unwrap();
        assert_eq!(detail["id"], id);
        let pages = host
            .dispatch(LibraryHostRequest {
                path: format!("GET documents/{id}/pages"),
                query: vec![("pages".into(), "1".into())],
                body: Value::Null,
            })
            .await
            .unwrap();
        assert!(pages["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Alpha"));
        // Schema PUT with pruning requires explicit confirmation.
        let schema = host
            .dispatch(LibraryHostRequest {
                path: "PUT schema".into(),
                query: vec![],
                body: json!({ "fields": { "tag": { "type": "string" } }, "confirm": true }),
            })
            .await
            .unwrap();
        assert_eq!(schema["success"], true);
        host.dispatch(LibraryHostRequest {
            path: format!("PATCH documents/{id}/metadata"),
            query: vec![],
            body: json!({ "metadata": { "tag": "tutorial" } }),
        })
        .await
        .unwrap();
        let conflict = host
            .dispatch(LibraryHostRequest {
                path: "PUT schema".into(),
                query: vec![],
                body: json!({ "fields": { "other": { "type": "string" } } }),
            })
            .await
            .unwrap_err();
        assert_eq!(conflict.code, xgrass_app::codes::CONFIRM_REQUIRED);
        let confirmed = host
            .dispatch(LibraryHostRequest {
                path: "PUT schema".into(),
                query: vec![],
                body: json!({ "fields": { "other": { "type": "string" } }, "confirm": true }),
            })
            .await
            .unwrap();
        assert_eq!(confirmed["updated_documents"], 1);
        // Reindex keeps the id.
        std::fs::write(root.join("guide.md"), "# Guide\n\nDelta epsilon.\n").unwrap();
        let reindexed = host
            .dispatch(LibraryHostRequest {
                path: format!("POST documents/{id}/reindex"),
                query: vec![],
                body: json!({ "path": "guide.md" }),
            })
            .await
            .unwrap();
        assert_eq!(reindexed["id"], id);
        let deleted = host
            .dispatch(LibraryHostRequest {
                path: format!("DELETE documents/{id}"),
                query: vec![],
                body: Value::Null,
            })
            .await
            .unwrap();
        assert_eq!(deleted["deleted"], true);
        let missing = host
            .dispatch(LibraryHostRequest {
                path: format!("GET documents/{id}"),
                query: vec![],
                body: Value::Null,
            })
            .await
            .unwrap_err();
        assert_eq!(missing.code, xgrass_app::codes::NOT_FOUND);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn focus_tool_schema_is_focus_only() {
        let root = temp_dir("focus");
        let manager = Arc::new(
            AppManager::new(AppConfig::new(root.join("apps"), root.join("work"))).unwrap(),
        );
        let support = KbTestSupport::new(&root.join("data"));
        let library = Arc::new(LibraryHost::new(
            Some(Arc::new(support.markdown_service())),
            None,
            Err("unused".into()),
            root.clone(),
        ));
        let provider = LibraryMcpProvider {
            manager,
            app_key: AppKey::release("library"),
            server: "app-library-library".into(),
            library,
        };
        assert_eq!(
            provider.tool_names(),
            vec!["mcp__app-library-library__focus".to_string()]
        );
        let tools = provider.tools();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].schema().name, "mcp__app-library-library__focus");
        let _ = AppChannel::Release;
        let _ = std::fs::remove_dir_all(root);
    }
}
