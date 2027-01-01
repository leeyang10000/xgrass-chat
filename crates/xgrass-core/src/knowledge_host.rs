//! Host Knowledge bridge: personal multi-collection knowledge base with
//! managed file copies, chunked uploads, artifact-to-collection import and
//! metadata/schema management. Document content/indexing is the shared
//! [`KbService`] also used by worker KB tools and citations.

use std::future::Future;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use base64::Engine;
use serde_json::{json, Value};
use xgrass_app::{AppError, AppKey, AppKnowledgeHost, LibraryHostRequest};
use xgrass_harness::llm::ToolSchema;
use xgrass_harness::tool::{DynamicTools, Tool, ToolContext, ToolOutcome};
use xgrass_harness::tools::kb::KbError;

use crate::artifacts::{ArtifactError, ArtifactFilter, ArtifactStore};
use crate::kb::{DocKind, IndexFileRequest, KbService};

const MAX_UPLOAD_BYTES: u64 = 50 * 1024 * 1024;
const MAX_UPLOAD_CHUNKS: u64 = 256;
const MAX_CHUNK_ENCODED_BYTES: usize = 1024 * 1024;
const MAX_MANAGED_BYTES: u64 = MAX_UPLOAD_BYTES;

pub(crate) struct KnowledgeHost {
    kb: RwLock<Option<Arc<KbService>>>,
    kb_error: RwLock<Option<String>>,
    artifacts: RwLock<Option<Result<Arc<ArtifactStore>, String>>>,
    workdir: RwLock<PathBuf>,
}

impl KnowledgeHost {
    pub(crate) fn new(
        kb: Option<Arc<KbService>>,
        kb_error: Option<String>,
        artifacts: Result<Arc<ArtifactStore>, String>,
        workdir: PathBuf,
    ) -> Self {
        Self {
            kb: RwLock::new(kb),
            kb_error: RwLock::new(kb_error),
            artifacts: RwLock::new(Some(artifacts)),
            workdir: RwLock::new(workdir),
        }
    }

    pub(crate) fn set_kb(&self, kb: Option<Arc<KbService>>, error: Option<String>) {
        *self.kb.write().expect("knowledge kb lock") = kb;
        *self.kb_error.write().expect("knowledge kb error lock") = error;
    }

    pub(crate) fn set_artifacts(
        &self,
        artifacts: Option<Arc<ArtifactStore>>,
        error: Option<String>,
    ) {
        *self.artifacts.write().expect("knowledge artifacts lock") =
            artifacts.map(Ok).or_else(|| {
                Some(Err(
                    error.unwrap_or_else(|| "artifact catalog unavailable".into())
                ))
            });
    }

    pub(crate) fn set_workdir(&self, workdir: &Path) {
        *self.workdir.write().expect("knowledge workdir lock") = workdir.to_path_buf();
    }

    fn kb(&self) -> Result<Arc<KbService>, AppError> {
        if let Some(kb) = self.kb.read().expect("knowledge kb lock").clone() {
            return Ok(kb);
        }
        let detail = self
            .kb_error
            .read()
            .expect("knowledge kb error lock")
            .clone()
            .unwrap_or_else(|| "knowledge base is not initialized".to_string());
        Err(AppError::new(
            xgrass_app::codes::SERVICE_FAILED,
            format!("knowledge base unavailable: {detail}"),
        ))
    }

    fn artifacts(&self) -> Result<Arc<ArtifactStore>, AppError> {
        let guard = self.artifacts.read().expect("knowledge artifacts lock");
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
        self.workdir.read().expect("knowledge workdir lock").clone()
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
            // ------------------------------------------------------ collections
            ("GET", ["collections"]) => {
                let kb = self.kb()?;
                run_blocking(move || kb.list_collections().map_err(kb_to_app)).await
            }
            ("POST", ["collections"]) => {
                let kb = self.kb()?;
                let name = request
                    .body
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                run_blocking(move || kb.create_collection(&name).map_err(kb_to_app)).await
            }
            ("PATCH", ["collections", id]) => {
                let kb = self.kb()?;
                let name = request
                    .body
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let id = id.to_string();
                run_blocking(move || kb.rename_collection(&id, &name).map_err(kb_to_app)).await
            }
            ("GET", ["collections", id, "impact"]) => {
                let kb = self.kb()?;
                let id = id.to_string();
                run_blocking(move || kb.collection_impact(&id).map_err(kb_to_app)).await
            }
            ("DELETE", ["collections", id]) => {
                let kb = self.kb()?;
                let id = id.to_string();
                let move_to = request
                    .body
                    .get("moveTo")
                    .or_else(|| request.body.get("move_to"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| query("moveTo").map(str::to_string));
                let confirm = request
                    .body
                    .get("confirm")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    || query("confirm").is_some_and(|value| value == "1" || value == "true");
                run_blocking(move || {
                    kb.delete_collection(&id, move_to.as_deref(), confirm)
                        .map_err(kb_to_app)
                })
                .await
            }
            // -------------------------------------------------------- documents
            ("GET", ["documents"]) => {
                let kb = self.kb()?;
                let offset = parse_u64(query("offset"), 0)?;
                let limit = parse_u64(query("limit"), 20)?;
                let collection = query("collectionId")
                    .or_else(|| query("collection_id"))
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string);
                run_blocking(move || match collection {
                    Some(id) => kb.browse_collection(&id, offset, limit).map_err(kb_to_app),
                    None => kb.browse_documents(offset, limit).map_err(kb_to_app),
                })
                .await
            }
            ("POST", ["search"]) => {
                let kb = self.kb()?;
                let body = request.body;
                run_blocking(move || kb.search(body).map_err(kb_to_app)).await
            }
            ("POST", ["documents", "from-artifact"]) => self.import_artifact(request.body).await,
            ("POST", ["documents", "index"]) => self.index_workspace_file(request.body).await,
            ("GET", ["documents", id]) => {
                let kb = self.kb()?;
                let id = id.to_string();
                run_blocking(move || document_detail(&kb, &id)).await
            }
            ("PATCH", ["documents", id]) => {
                let kb = self.kb()?;
                let id = id.to_string();
                let body = request
                    .body
                    .as_object()
                    .ok_or_else(|| {
                        AppError::new(xgrass_app::codes::VALIDATION, "body must be an object")
                    })?
                    .clone();
                run_blocking(move || {
                    let name = body.get("name").and_then(Value::as_str);
                    let description = body.get("description").and_then(Value::as_str);
                    let metadata = body.get("metadata").cloned();
                    kb.edit_document_by_id(&id, name, description, metadata)
                        .map_err(kb_to_app)
                })
                .await
            }
            ("POST", ["documents", id, "move"]) => {
                let kb = self.kb()?;
                let id = id.to_string();
                let collection_id = request
                    .body
                    .get("collectionId")
                    .or_else(|| request.body.get("collection_id"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| {
                        AppError::new(xgrass_app::codes::VALIDATION, "collectionId is required")
                    })?
                    .to_string();
                run_blocking(move || {
                    kb.move_document_by_id(&id, &collection_id)
                        .map_err(kb_to_app)
                })
                .await
            }
            ("POST", ["documents", id, "reindex"]) => {
                let kb = self.kb()?;
                let id = id.to_string();
                let metadata = request.body.get("metadata").cloned();
                self.reindex_managed(kb, id, metadata).await
            }
            ("GET", ["documents", id, "structure"]) => {
                let kb = self.kb()?;
                let id = id.to_string();
                let part = parse_u64(query("part"), 1)?;
                run_blocking(move || {
                    let key = resolve_document_id(&kb, &id)?;
                    kb.document_structure_by_id(&key, part).map_err(kb_to_app)
                })
                .await
            }
            ("GET", ["documents", id, "pages"]) => {
                let kb = self.kb()?;
                let id = id.to_string();
                let pages = query("pages").unwrap_or("1").to_string();
                run_blocking(move || {
                    let key = resolve_document_id(&kb, &id)?;
                    kb.page_content_by_id(&key, &pages).map_err(kb_to_app)
                })
                .await
            }
            ("DELETE", ["documents", id]) => {
                let kb = self.kb()?;
                let id = id.to_string();
                let collection = query("collectionId")
                    .or_else(|| query("collection_id"))
                    .map(str::to_string);
                run_blocking(move || {
                    if let Ok(name) = kb.get_document(&id) {
                        let names = vec![name
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or(id.as_str())
                            .to_string()];
                        return kb
                            .remove_documents_in(&names, collection.as_deref())
                            .map_err(kb_to_app);
                    }
                    kb.delete_document_by_id(&id).map_err(kb_to_app)
                })
                .await
            }
            // ---------------------------------------------------------- uploads
            ("POST", ["uploads"]) => {
                let kb = self.kb()?;
                let body = request.body.as_object().ok_or_else(|| {
                    AppError::new(xgrass_app::codes::VALIDATION, "body must be an object")
                })?;
                let name = body
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| {
                        AppError::new(xgrass_app::codes::VALIDATION, "name is required")
                    })?
                    .to_string();
                let size = body.get("size").and_then(Value::as_u64).ok_or_else(|| {
                    AppError::new(xgrass_app::codes::VALIDATION, "size is required")
                })?;
                let chunks = body.get("chunks").and_then(Value::as_u64).ok_or_else(|| {
                    AppError::new(xgrass_app::codes::VALIDATION, "chunks is required")
                })?;
                let collection_id = body
                    .get("collectionId")
                    .or_else(|| body.get("collection_id"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let replace_id = body
                    .get("replaceDocumentId")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                run_blocking(move || {
                    init_upload(&kb, &name, size, chunks, collection_id, replace_id)
                })
                .await
            }
            ("PUT", ["uploads", id, "chunks", index]) => {
                let kb = self.kb()?;
                let id = id.to_string();
                let index = index.parse::<u64>().map_err(|_| {
                    AppError::new(
                        xgrass_app::codes::VALIDATION,
                        "chunk index must be an integer",
                    )
                })?;
                let data = request
                    .body
                    .get("data")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        AppError::new(xgrass_app::codes::VALIDATION, "chunk data is required")
                    })?
                    .to_string();
                run_blocking(move || write_upload_chunk(&kb, &id, index, &data)).await
            }
            ("POST", ["uploads", id, "complete"]) => {
                let kb = self.kb()?;
                let id = id.to_string();
                let metadata = request.body.get("metadata").cloned();
                let description = request
                    .body
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                complete_upload(kb, id, metadata, description).await
            }
            ("DELETE", ["uploads", id]) => {
                let kb = self.kb()?;
                let id = id.to_string();
                run_blocking(move || cancel_upload(&kb, &id)).await
            }
            // -------------------------------------------------------- artifacts
            ("GET", ["artifacts"]) => {
                let store = self.artifacts()?;
                let workdir = self.workdir();
                let search = query("search").unwrap_or("").to_string();
                run_blocking(move || {
                    store.backfill_workspace(&workdir);
                    store
                        .list_filtered(
                            &workdir,
                            &ArtifactFilter {
                                search,
                                limit: 50,
                                ..ArtifactFilter::default()
                            },
                        )
                        .map_err(artifact_to_app)
                })
                .await
            }
            // ----------------------------------------------------------- schema
            ("GET", ["schema"]) => {
                let kb = self.kb()?;
                run_blocking(move || kb.metadata_schema().map_err(kb_to_app)).await
            }
            ("PUT", ["schema"]) => {
                let kb = self.kb()?;
                let body = request.body;
                let fields = body.get("fields").cloned().unwrap_or(body.clone());
                let confirmed = body
                    .get("confirm")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                run_blocking(move || {
                    let preview = kb.preview_schema_change(fields.clone()).map_err(kb_to_app)?;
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
                    kb.set_metadata_schema(fields).map_err(kb_to_app)
                })
                .await
            }
            _ => Err(AppError::new(
                xgrass_app::codes::NOT_FOUND,
                "knowledge route not found",
            )),
        }
    }

    async fn reindex_managed(
        &self,
        kb: Arc<KbService>,
        id: String,
        metadata: Option<Value>,
    ) -> Result<Value, AppError> {
        let detail = {
            let kb = kb.clone();
            let id = id.clone();
            run_blocking(move || kb.document_by_id(&id).map_err(kb_to_app)).await?
        };
        if detail.get("managedAvailable").and_then(Value::as_bool) != Some(true) {
            return Err(AppError::new(
                "SOURCE_UNAVAILABLE",
                "this document has no available managed copy; choose a file to replace it",
            ));
        }
        let metadata = metadata
            .unwrap_or_else(|| detail.get("metadata").cloned().unwrap_or_else(|| json!({})));
        let absolute_path = {
            let kb = kb.clone();
            let id = id.clone();
            run_blocking(move || kb.managed_absolute_for_id(&id).map_err(kb_to_app)).await?
        };
        kb_index_file(
            kb,
            IndexFileRequest {
                absolute_path,
                requested_name: None,
                metadata,
                cancel: None,
                existing_id: Some(id),
                source_path: None,
                collection_id: None,
                managed_path: None,
                source_artifact_id: None,
            },
        )
        .await
    }

    async fn import_artifact(&self, body: Value) -> Result<Value, AppError> {
        let kb = self.kb()?;
        let store = self.artifacts()?;
        let workdir = self.workdir();
        let body = body.as_object().ok_or_else(|| {
            AppError::new(xgrass_app::codes::VALIDATION, "body must be an object")
        })?;
        let artifact_id = body
            .get("artifactId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| AppError::new(xgrass_app::codes::VALIDATION, "artifactId is required"))?
            .to_string();
        let collection_id = body
            .get("collectionId")
            .or_else(|| body.get("collection_id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let requested_name = body
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let description = body
            .get("description")
            .and_then(Value::as_str)
            .map(str::to_string);
        let (relative, absolute, info) = run_blocking(move || {
            store
                .resolve_artifact(&workdir, &artifact_id)
                .map_err(artifact_to_app)
        })
        .await?;
        let default_name = requested_name.unwrap_or_else(|| {
            Path::new(&relative)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("artifact")
                .to_string()
        });
        if DocKind::from_path(Path::new(&default_name)).is_none() {
            return Err(AppError::new(
                xgrass_app::codes::VALIDATION,
                "unsupported file type; use PDF, DOCX, PPTX, Markdown or TXT",
            ));
        }
        let (managed_rel, managed_abs, root) = prepare_managed_path(&kb, &default_name)?;
        copy_bounded(&absolute, &managed_abs, MAX_MANAGED_BYTES).map_err(|error| {
            let _ = std::fs::remove_file(&managed_abs);
            AppError::new(xgrass_app::codes::IO, error)
        })?;
        let metadata = body.get("metadata").cloned().unwrap_or_else(|| json!({}));
        let description = description.or_else(|| {
            info.get("description")
                .and_then(Value::as_str)
                .filter(|text| !text.trim().is_empty())
                .map(str::to_string)
        });
        let request = IndexFileRequest {
            absolute_path: managed_abs.clone(),
            requested_name: Some(default_name),
            metadata,
            cancel: None,
            existing_id: None,
            source_path: Some(relative),
            collection_id,
            managed_path: Some(managed_rel),
            source_artifact_id: info.get("id").and_then(Value::as_str).map(str::to_string),
        };
        let result = kb_index_file_with_description(kb.clone(), request, description).await;
        if result.is_err() {
            let _ = std::fs::remove_file(&managed_abs);
            if let Some(parent) = managed_abs.parent() {
                let _ = std::fs::remove_dir(parent);
            }
            let _ = root;
        }
        result
    }

    async fn index_workspace_file(&self, body: Value) -> Result<Value, AppError> {
        let kb = self.kb()?;
        let workdir = self.workdir();
        let object = body.as_object().ok_or_else(|| {
            AppError::new(xgrass_app::codes::VALIDATION, "body must be an object")
        })?;
        let relative = object
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| AppError::new(xgrass_app::codes::VALIDATION, "path is required"))?;
        let absolute = resolve_workspace_path(&workdir, relative)?;
        let requested_name = object
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let collection_id = object
            .get("collectionId")
            .or_else(|| object.get("collection_id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let metadata = object.get("metadata").cloned().unwrap_or_else(|| json!({}));
        kb_index_file(
            kb,
            IndexFileRequest {
                absolute_path: absolute,
                requested_name,
                metadata,
                cancel: None,
                existing_id: None,
                source_path: Some(relative.replace('\\', "/")),
                collection_id,
                managed_path: None,
                source_artifact_id: None,
            },
        )
        .await
    }
}

fn resolve_workspace_path(workdir: &Path, relative: &str) -> Result<PathBuf, AppError> {
    let candidate = Path::new(relative);
    if candidate.is_absolute() || relative.contains('\0') {
        return Err(AppError::new(
            xgrass_app::codes::PATH_ESCAPE,
            "path must be a workspace-relative file",
        ));
    }
    let joined = workdir.join(candidate);
    let work = workdir
        .canonicalize()
        .unwrap_or_else(|_| workdir.to_path_buf());
    let absolute = joined.canonicalize().map_err(|error| {
        AppError::new(
            xgrass_app::codes::NOT_FOUND,
            format!("cannot read {relative}: {error}"),
        )
    })?;
    if !absolute.starts_with(&work) {
        return Err(AppError::new(
            xgrass_app::codes::PATH_ESCAPE,
            "path must stay inside the workspace",
        ));
    }
    Ok(absolute)
}

fn resolve_document_id(kb: &KbService, key: &str) -> Result<String, AppError> {
    if kb.document_by_id(key).is_ok() {
        return Ok(key.to_string());
    }
    let document = kb.get_document(key).map_err(kb_to_app)?;
    document
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| AppError::new(xgrass_app::codes::NOT_FOUND, "document not found"))
}

fn document_detail(kb: &KbService, key: &str) -> Result<Value, AppError> {
    match kb.document_by_id(key) {
        Ok(value) => Ok(value),
        Err(_) => kb.get_document(key).map_err(kb_to_app),
    }
}

impl AppKnowledgeHost for KnowledgeHost {
    fn handle<'a>(
        &'a self,
        _app_key: &'a str,
        request: LibraryHostRequest,
    ) -> Pin<Box<dyn Future<Output = Result<Value, AppError>> + Send + 'a>> {
        Box::pin(self.dispatch(request))
    }
}

async fn kb_index_file(kb: Arc<KbService>, request: IndexFileRequest) -> Result<Value, AppError> {
    kb.index_file(request).await.map_err(kb_to_app)
}

async fn kb_index_file_with_description(
    kb: Arc<KbService>,
    request: IndexFileRequest,
    description: Option<String>,
) -> Result<Value, AppError> {
    let mut result = kb.index_file(request).await.map_err(kb_to_app)?;
    if let Some(description) = description.filter(|text| !text.trim().is_empty()) {
        if let Some(id) = result.get("id").and_then(Value::as_str).map(str::to_string) {
            let kb2 = kb.clone();
            let desc = description.clone();
            let _ = run_blocking(move || {
                kb2.edit_document_by_id(&id, None, Some(&desc), None)
                    .map_err(kb_to_app)
            })
            .await;
            result["description"] = json!(description);
        }
    }
    Ok(result)
}

async fn run_blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, AppError> + Send + 'static,
) -> Result<T, AppError> {
    tokio::task::spawn_blocking(work).await.map_err(|error| {
        AppError::new(
            xgrass_app::codes::SERVICE_FAILED,
            format!("knowledge operation failed: {error}"),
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
        "CONFIRM_REQUIRED" => xgrass_app::codes::CONFIRM_REQUIRED,
        "ALREADY_EXISTS" => xgrass_app::codes::ALREADY_EXISTS,
        "DOCUMENT_EXTRACT_FAILED" | "EXTRACT_FAILED" | "RUNTIME_UNAVAILABLE" | "SUMMARY_FAILED" => {
            xgrass_app::codes::EXTRACT_FAILED
        }
        other => other,
    };
    AppError::new(code, error.message)
}

fn artifact_to_app(error: ArtifactError) -> AppError {
    crate::library_host::artifact_to_app(error)
}

fn safe_managed_name(raw: &str) -> String {
    let base = Path::new(raw)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("document");
    let cleaned: String = base
        .chars()
        .map(|ch| {
            if ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    let cleaned = if cleaned.is_empty() {
        "document".to_string()
    } else {
        cleaned
    };
    cleaned.chars().take(180).collect()
}

fn prepare_managed_path(
    kb: &KbService,
    name: &str,
) -> Result<(String, PathBuf, PathBuf), AppError> {
    let root = kb.shared().root().to_path_buf();
    let safe = safe_managed_name(name);
    let rel = format!("files/{}/{}", uuid::Uuid::new_v4().simple(), safe);
    let abs = root.join(&rel);
    if let Some(parent) = abs.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            AppError::new(
                xgrass_app::codes::IO,
                format!("cannot create managed file directory: {error}"),
            )
        })?;
    }
    Ok((rel, abs, root))
}

fn copy_bounded(source: &Path, target: &Path, limit: u64) -> Result<u64, String> {
    let mut input = std::fs::File::open(source).map_err(|error| format!("open source: {error}"))?;
    let mut output =
        std::fs::File::create(target).map_err(|error| format!("create managed copy: {error}"))?;
    let mut limited = (&mut input).take(limit + 1);
    let copied = std::io::copy(&mut limited, &mut output)
        .map_err(|error| format!("copy managed file: {error}"))?;
    if copied > limit {
        drop(output);
        let _ = std::fs::remove_file(target);
        return Err("file exceeds the managed-copy size limit".into());
    }
    output.flush().map_err(|error| error.to_string())?;
    Ok(copied)
}

struct UploadState {
    name: String,
    size: u64,
    chunks: u64,
    collection_id: Option<String>,
    replace_document_id: Option<String>,
}

fn uploads_root(kb: &KbService) -> PathBuf {
    kb.shared().root().join("uploads")
}

fn upload_dir(kb: &KbService, id: &str) -> Result<PathBuf, AppError> {
    if id.is_empty()
        || id.len() > 80
        || !id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err(AppError::new(
            xgrass_app::codes::VALIDATION,
            "invalid upload id",
        ));
    }
    Ok(uploads_root(kb).join(id))
}

fn load_upload(dir: &Path) -> Result<UploadState, AppError> {
    let raw = std::fs::read_to_string(dir.join("upload.json"))
        .map_err(|_| AppError::new(xgrass_app::codes::NOT_FOUND, "upload not found or expired"))?;
    let value: Value = serde_json::from_str(&raw).map_err(|error| {
        AppError::new(
            xgrass_app::codes::SERVICE_FAILED,
            format!("invalid upload state: {error}"),
        )
    })?;
    Ok(UploadState {
        name: value
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("document")
            .to_string(),
        size: value.get("size").and_then(Value::as_u64).unwrap_or(0),
        chunks: value.get("chunks").and_then(Value::as_u64).unwrap_or(0),
        collection_id: value
            .get("collectionId")
            .and_then(Value::as_str)
            .map(str::to_string),
        replace_document_id: value
            .get("replaceDocumentId")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

fn init_upload(
    kb: &KbService,
    name: &str,
    size: u64,
    chunks: u64,
    collection_id: Option<String>,
    replace_document_id: Option<String>,
) -> Result<Value, AppError> {
    let safe = safe_managed_name(name);
    if DocKind::from_path(Path::new(&safe)).is_none() {
        return Err(AppError::new(
            xgrass_app::codes::VALIDATION,
            "unsupported file type; use PDF, DOCX, PPTX, Markdown or TXT",
        ));
    }
    if size == 0 || size > MAX_UPLOAD_BYTES {
        return Err(AppError::new(
            xgrass_app::codes::PAYLOAD_TOO_LARGE,
            format!("file size must be between 1 and {MAX_UPLOAD_BYTES} bytes"),
        ));
    }
    if chunks == 0 || chunks > MAX_UPLOAD_CHUNKS {
        return Err(AppError::new(
            xgrass_app::codes::VALIDATION,
            format!("chunks must be between 1 and {MAX_UPLOAD_CHUNKS}"),
        ));
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let dir = uploads_root(kb).join(&id);
    std::fs::create_dir_all(&dir).map_err(|error| {
        AppError::new(
            xgrass_app::codes::IO,
            format!("cannot create upload directory: {error}"),
        )
    })?;
    let state = json!({
        "name": safe,
        "size": size,
        "chunks": chunks,
        "collectionId": collection_id,
        "replaceDocumentId": replace_document_id,
    });
    let encoded = serde_json::to_vec(&state)
        .map_err(|error| AppError::new(xgrass_app::codes::SERVICE_FAILED, error.to_string()))?;
    std::fs::write(dir.join("upload.json"), encoded).map_err(|error| {
        AppError::new(
            xgrass_app::codes::IO,
            format!("cannot store upload state: {error}"),
        )
    })?;
    Ok(json!({
        "success": true,
        "uploadId": id,
        "chunkSize": 512 * 1024,
        "chunks": chunks,
    }))
}

fn write_upload_chunk(kb: &KbService, id: &str, index: u64, data: &str) -> Result<Value, AppError> {
    let dir = upload_dir(kb, id)?;
    let state = load_upload(&dir)?;
    if index >= state.chunks {
        return Err(AppError::new(
            xgrass_app::codes::VALIDATION,
            "chunk index out of range",
        ));
    }
    if data.len() > MAX_CHUNK_ENCODED_BYTES {
        return Err(AppError::new(
            xgrass_app::codes::PAYLOAD_TOO_LARGE,
            "upload chunk exceeds the chunk size limit",
        ));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| AppError::new(xgrass_app::codes::VALIDATION, "chunk data must be base64"))?;
    let path = dir.join(format!("chunk-{index:04}.part"));
    std::fs::write(&path, &bytes).map_err(|error| {
        AppError::new(
            xgrass_app::codes::IO,
            format!("cannot store upload chunk: {error}"),
        )
    })?;
    Ok(json!({
        "success": true,
        "uploadId": id,
        "index": index,
        "received": bytes.len(),
    }))
}

async fn complete_upload(
    kb: Arc<KbService>,
    id: String,
    metadata: Option<Value>,
    description: Option<String>,
) -> Result<Value, AppError> {
    let prepared = {
        let kb = kb.clone();
        let id = id.clone();
        run_blocking(move || {
            let dir = upload_dir(&kb, &id)?;
            let state = load_upload(&dir)?;
            let mut total = 0u64;
            let mut combined = Vec::new();
            for index in 0..state.chunks {
                let path = dir.join(format!("chunk-{index:04}.part"));
                let bytes = std::fs::read(&path).map_err(|_| {
                    AppError::new(
                        xgrass_app::codes::VALIDATION,
                        format!("upload is missing chunk {index}"),
                    )
                })?;
                total += bytes.len() as u64;
                if total > state.size || total > MAX_UPLOAD_BYTES {
                    return Err(AppError::new(
                        xgrass_app::codes::VALIDATION,
                        "uploaded bytes exceed the declared file size",
                    ));
                }
                combined.extend_from_slice(&bytes);
            }
            if total != state.size {
                return Err(AppError::new(
                    xgrass_app::codes::VALIDATION,
                    format!(
                        "upload size mismatch: expected {} bytes, got {total}",
                        state.size
                    ),
                ));
            }
            let (managed_rel, managed_abs, _root) = prepare_managed_path(&kb, &state.name)?;
            std::fs::write(&managed_abs, &combined).map_err(|error| {
                let _ = std::fs::remove_file(&managed_abs);
                AppError::new(
                    xgrass_app::codes::IO,
                    format!("cannot write managed copy: {error}"),
                )
            })?;
            Ok((dir, state, managed_rel, managed_abs))
        })
        .await?
    };
    let (dir, state, managed_rel, managed_abs) = prepared;
    let metadata = metadata.unwrap_or_else(|| json!({}));
    let request = IndexFileRequest {
        absolute_path: managed_abs.clone(),
        requested_name: Some(state.name.clone()),
        metadata,
        cancel: None,
        existing_id: state.replace_document_id.clone(),
        source_path: None,
        collection_id: state.collection_id.clone(),
        managed_path: Some(managed_rel),
        source_artifact_id: None,
    };
    match kb_index_file_with_description(kb, request, description).await {
        Ok(value) => {
            let _ = std::fs::remove_dir_all(&dir);
            Ok(value)
        }
        Err(error) => {
            let _ = std::fs::remove_file(&managed_abs);
            if let Some(parent) = managed_abs.parent() {
                let _ = std::fs::remove_dir(parent);
            }
            Err(error)
        }
    }
}

fn cancel_upload(kb: &KbService, id: &str) -> Result<Value, AppError> {
    let dir = upload_dir(kb, id)?;
    let _ = std::fs::remove_dir_all(&dir);
    Ok(json!({ "success": true, "uploadId": id, "cancelled": true }))
}

// ---------------------------------------------------------------------------
// Knowledge host MCP provider: focus only

pub(crate) struct KnowledgeMcpProvider {
    pub(crate) manager: Arc<xgrass_app::AppManager>,
    pub(crate) app_key: AppKey,
    pub(crate) server: String,
    pub(crate) knowledge: Arc<KnowledgeHost>,
}

impl KnowledgeMcpProvider {
    pub(crate) fn tool_names(&self) -> Vec<String> {
        vec![format!("mcp__{}__focus", self.server)]
    }
}

impl DynamicTools for KnowledgeMcpProvider {
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        vec![Arc::new(KnowledgeFocusTool {
            manager: self.manager.clone(),
            app_key: self.app_key.clone(),
            server: self.server.clone(),
            knowledge: self.knowledge.clone(),
        })]
    }
}

struct KnowledgeFocusTool {
    manager: Arc<xgrass_app::AppManager>,
    app_key: AppKey,
    server: String,
    knowledge: Arc<KnowledgeHost>,
}

#[async_trait]
impl Tool for KnowledgeFocusTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            format!("mcp__{}__focus", self.server),
            "Show the Knowledge app and optionally focus one collection or document by id. Display only: it never returns document contents or access tokens.",
            json!({
                "type": "object",
                "properties": {
                    "collectionId": { "type": "string", "description": "Collection id to open." },
                    "documentId": { "type": "string", "description": "Document id to select." }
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
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let collection_id = args
            .get("collectionId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        if document_id.is_none() && collection_id.is_none() {
            // Just bring the app forward.
        }
        if let Some(id) = document_id.as_deref() {
            let Ok(kb) = self.knowledge.kb() else {
                return ToolOutcome::failure(
                    &name,
                    "KB_UNAVAILABLE",
                    "knowledge base is unavailable",
                );
            };
            if let Err(error) = kb.document_by_id(id) {
                return ToolOutcome::failure(&name, "NOT_FOUND", error.message);
            }
        }
        let (kind, id) = if let Some(id) = document_id {
            ("document", id)
        } else if let Some(id) = collection_id {
            ("collection", id)
        } else {
            ("app", String::new())
        };
        match self.manager.publish_focus(&self.app_key, kind, &id) {
            Ok(seq) => ToolOutcome::success(format!(
                "Knowledge focus requested (seq {seq}){}",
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
    use crate::kb::tests_support::KbTestSupport;
    use crate::kb::DEFAULT_COLLECTION_ID;
    use base64::Engine;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xgrass-knowledge-{label}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn demo_host(root: &Path) -> (Arc<KbService>, Arc<KnowledgeHost>) {
        let support = KbTestSupport::new(&root.join("data"));
        let kb = Arc::new(support.markdown_service());
        let artifacts = ArtifactStore::open(&root.join("data"))
            .map(Arc::new)
            .map_err(|e| e.to_string());
        let host = Arc::new(KnowledgeHost::new(
            Some(kb.clone()),
            None,
            artifacts,
            root.join("work"),
        ));
        (kb, host)
    }

    async fn call(
        host: &Arc<KnowledgeHost>,
        method: &str,
        path: &str,
        body: Value,
    ) -> Result<Value, AppError> {
        host.dispatch(LibraryHostRequest {
            path: format!("{method} {path}"),
            query: vec![],
            body,
        })
        .await
    }

    async fn upload_small(
        host: &Arc<KnowledgeHost>,
        name: &str,
        text: &str,
        collection: Option<&str>,
        replace: Option<&str>,
    ) -> Result<Value, AppError> {
        let bytes = text.as_bytes();
        let init = call(
            host,
            "POST",
            "uploads",
            json!({
                "name": name,
                "size": bytes.len() as u64,
                "chunks": 1,
                "collectionId": collection,
                "replaceDocumentId": replace,
            }),
        )
        .await?;
        let id = init["uploadId"].as_str().unwrap().to_string();
        call(
            host,
            "PUT",
            &format!("uploads/{id}/chunks/0"),
            json!({ "data": base64::engine::general_purpose::STANDARD.encode(bytes) }),
        )
        .await?;
        call(host, "POST", &format!("uploads/{id}/complete"), json!({})).await
    }

    #[tokio::test]
    async fn collections_filter_search_move_and_delete_with_default_migration() {
        let root = temp_dir("collections");
        let (kb, host) = demo_host(&root);
        let created = call(&host, "POST", "collections", json!({ "name": "Work" }))
            .await
            .unwrap();
        let work = created["id"].as_str().unwrap().to_string();
        let renamed = call(
            &host,
            "PATCH",
            &format!("collections/{work}"),
            json!({ "name": "Work Docs" }),
        )
        .await
        .unwrap();
        assert_eq!(renamed["name"], "Work Docs");
        // Two collections can contain same-named documents.
        let first = upload_small(
            &host,
            "guide.md",
            "# Guide\n\nAlpha project notes.",
            None,
            None,
        )
        .await
        .unwrap();
        let first_id = first["id"].as_str().unwrap().to_string();
        let second = upload_small(
            &host,
            "guide.md",
            "# Guide\n\nBeta project notes.",
            Some(&work),
            None,
        )
        .await
        .unwrap();
        let second_id = second["id"].as_str().unwrap().to_string();
        assert_ne!(first_id, second_id);
        // Search filters before pagination totals.
        let in_work = call(
            &host,
            "POST",
            "search",
            json!({ "query": "project", "collectionId": work }),
        )
        .await
        .unwrap();
        assert_eq!(in_work["total"], 1);
        assert_eq!(in_work["documents"][0]["id"], second_id);
        let in_default = call(
            &host,
            "POST",
            "search",
            json!({ "query": "project", "collectionId": DEFAULT_COLLECTION_ID }),
        )
        .await
        .unwrap();
        assert_eq!(in_default["total"], 1);
        assert_eq!(in_default["documents"][0]["id"], first_id);
        let all = call(&host, "POST", "search", json!({ "query": "project" }))
            .await
            .unwrap();
        assert_eq!(all["total"], 2);
        // Same-name legacy remove is ambiguous across collections; scoped works.
        let ambiguous = kb.remove_documents(&["guide.md".to_string()]).unwrap();
        assert_eq!(ambiguous["results"][0]["status"], "ambiguous");
        assert!(kb.document_by_id(&second_id).is_ok());
        let removed = kb
            .remove_documents_in(&["guide.md".to_string()], Some(&work))
            .unwrap();
        assert_eq!(removed["results"][0]["status"], "deleted");
        assert!(kb.document_by_id(&second_id).is_err());
        assert!(kb.document_by_id(&first_id).is_ok());
        // Move back and delete collection requiring confirmation; default not deletable.
        kb.move_document_by_id(&first_id, &work).unwrap();
        let impact = call(
            &host,
            "GET",
            &format!("collections/{work}/impact"),
            Value::Null,
        )
        .await
        .unwrap();
        assert_eq!(impact["documentCount"], 1);
        let needs_confirm = call(&host, "DELETE", &format!("collections/{work}"), json!({}))
            .await
            .unwrap_err();
        assert_eq!(needs_confirm.code, xgrass_app::codes::CONFIRM_REQUIRED);
        let deleted = call(
            &host,
            "DELETE",
            &format!("collections/{work}"),
            json!({ "confirm": true }),
        )
        .await
        .unwrap();
        assert_eq!(deleted["movedDocuments"], 1);
        let doc = call(&host, "GET", &format!("documents/{first_id}"), Value::Null)
            .await
            .unwrap();
        assert_eq!(doc["collectionId"], DEFAULT_COLLECTION_ID);
        let default_delete = call(
            &host,
            "DELETE",
            "collections/default",
            json!({ "confirm": true }),
        )
        .await
        .unwrap_err();
        assert_eq!(default_delete.code, xgrass_app::codes::VALIDATION);
        let collections = call(&host, "GET", "collections", Value::Null)
            .await
            .unwrap();
        assert_eq!(collections["collections"].as_array().unwrap().len(), 1);
        assert_eq!(collections["collections"][0]["id"], DEFAULT_COLLECTION_ID);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn managed_copy_upload_replace_rollback_and_artifact_import_preserve_originals() {
        let root = temp_dir("managed");
        let (kb, host) = demo_host(&root);
        let work = root.join("work");
        std::fs::create_dir_all(work.join("tasks/3")).unwrap();
        let original = work.join("tasks/3/report.md");
        std::fs::write(&original, "# Report\n\nOriginal delivered content").unwrap();
        // Store one delivered artifact.
        let store = ArtifactStore::open(&root.join("data")).unwrap();
        store.record_delivery(
            &work,
            &work.join("tasks/3"),
            3,
            "s3",
            "delivery-3",
            &[json!({ "path": original.to_string_lossy(), "description": "final" })],
        );
        let collected = call(&host, "POST", "collections", json!({ "name": "Personal" }))
            .await
            .unwrap();
        let collection = collected["id"].as_str().unwrap().to_string();
        // Import artifact by id into selected collection.
        let imported = call(
            &host,
            "POST",
            "documents/from-artifact",
            json!({
                "artifactId": store.list(&work, 0, 5, None).unwrap()["items"][0]["id"],
                "collectionId": collection,
            }),
        )
        .await
        .unwrap();
        let doc_id = imported["id"].as_str().unwrap().to_string();
        let detail = call(&host, "GET", &format!("documents/{doc_id}"), Value::Null)
            .await
            .unwrap();
        assert_eq!(detail["collectionId"], collection);
        assert_eq!(detail["managedAvailable"], true);
        assert_eq!(detail["sourceArtifactId"].is_string(), true);
        assert_eq!(detail["source"], "tasks/3/report.md");
        let pages = call(
            &host,
            "GET",
            &format!("documents/{doc_id}/pages"),
            Value::Null,
        )
        .await
        .unwrap();
        assert!(pages["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Original delivered content"));
        // Replace succeeds: index and managed copy switch, original file untouched.
        let old_managed = kb.managed_absolute_for_id(&doc_id).unwrap();
        let replaced = upload_small(
            &host,
            "report.md",
            "# Report\n\nReplaced content",
            None,
            Some(&doc_id),
        )
        .await
        .unwrap();
        assert_eq!(replaced["id"], doc_id);
        let new_managed = kb.managed_absolute_for_id(&doc_id).unwrap();
        assert_ne!(old_managed, new_managed);
        assert!(!old_managed.exists());
        assert!(new_managed.exists());
        let pages = call(
            &host,
            "GET",
            &format!("documents/{doc_id}/pages"),
            Value::Null,
        )
        .await
        .unwrap();
        assert!(pages["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Replaced content"));
        // Replace extraction failure keeps old content, index and managed copy.
        let failed = upload_small(&host, "report.md", "   \n  ", None, Some(&doc_id))
            .await
            .unwrap_err();
        assert_eq!(failed.code, xgrass_app::codes::VALIDATION);
        let pages = call(
            &host,
            "GET",
            &format!("documents/{doc_id}/pages"),
            Value::Null,
        )
        .await
        .unwrap();
        assert!(pages["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Replaced content"));
        assert!(new_managed.exists());
        // Reindex managed copy works without original workspace source.
        std::fs::remove_file(&original).unwrap();
        let reindexed = call(
            &host,
            "POST",
            &format!("documents/{doc_id}/reindex"),
            json!({}),
        )
        .await
        .unwrap();
        assert_eq!(reindexed["id"], doc_id);
        // Delete removes KB record + managed copy, never original (already gone/recreate).
        std::fs::write(&original, "keep me").unwrap();
        call(&host, "DELETE", &format!("documents/{doc_id}"), Value::Null)
            .await
            .unwrap();
        assert!(!new_managed.exists());
        assert_eq!(std::fs::read_to_string(&original).unwrap(), "keep me");
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn legacy_manifest_without_collections_keeps_ids_index_and_default_collection() {
        let root = temp_dir("legacy");
        let (kb, host) = demo_host(&root);
        let imported = upload_small(
            &host,
            "legacy.md",
            "# Legacy\n\nFindable legacyalpha text",
            None,
            None,
        )
        .await
        .unwrap();
        let id = imported["id"].as_str().unwrap().to_string();
        // Simulate the pre-collections manifest shape.
        let manifest_path = root.join("data/kb/manifest.json");
        let mut manifest: Value =
            serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
        manifest.as_object_mut().unwrap().remove("collections");
        if let Some(doc) = manifest["documents"].as_array_mut().unwrap().first_mut() {
            doc.as_object_mut().unwrap().remove("collection_id");
            doc.as_object_mut().unwrap().remove("managed_path");
        }
        std::fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
        drop(kb);
        drop(host);
        let (kb2, host2) = demo_host(&root);
        let collections = host2
            .dispatch(LibraryHostRequest {
                path: "GET collections".into(),
                query: vec![],
                body: Value::Null,
            })
            .await
            .unwrap();
        assert_eq!(collections["collections"][0]["id"], DEFAULT_COLLECTION_ID);
        assert_eq!(collections["collections"][0]["documentCount"], 1);
        let doc = call(&host2, "GET", &format!("documents/{id}"), Value::Null)
            .await
            .unwrap();
        assert_eq!(doc["id"], id);
        assert_eq!(doc["collectionId"], DEFAULT_COLLECTION_ID);
        let found = kb2.search(json!({ "query": "legacyalpha" })).unwrap();
        assert_eq!(found["total"], 1);
        assert_eq!(found["documents"][0]["id"], id);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn upload_chunk_validation_rejects_oversize_and_missing_chunks() {
        let root = temp_dir("upload-validation");
        let (_kb, host) = demo_host(&root);
        let bad_type = call(
            &host,
            "POST",
            "uploads",
            json!({
                "name": "evil.exe", "size": 4, "chunks": 1, "collectionId": "default"
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(bad_type.code, xgrass_app::codes::VALIDATION);
        let init = call(
            &host,
            "POST",
            "uploads",
            json!({
                "name": "a.md", "size": 4, "chunks": 2, "collectionId": "default"
            }),
        )
        .await
        .unwrap();
        let id = init["uploadId"].as_str().unwrap().to_string();
        call(
            &host,
            "PUT",
            &format!("uploads/{id}/chunks/0"),
            json!({ "data": "YWJj" }),
        )
        .await
        .unwrap();
        let missing = call(&host, "POST", &format!("uploads/{id}/complete"), json!({}))
            .await
            .unwrap_err();
        assert_eq!(missing.code, xgrass_app::codes::VALIDATION);
        let out_of_range = call(
            &host,
            "PUT",
            &format!("uploads/{id}/chunks/2"),
            json!({ "data": "YWJj" }),
        )
        .await
        .unwrap_err();
        assert_eq!(out_of_range.code, xgrass_app::codes::VALIDATION);
        call(&host, "DELETE", &format!("uploads/{id}"), Value::Null)
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(root);
    }
}
