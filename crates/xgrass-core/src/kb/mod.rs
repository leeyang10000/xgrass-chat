//! PageIndex-style knowledge base: JSON documents plus a SQLite FTS5 index.
//!
//! Each document is a JSON folder under `data_dir/kb/docs/{id}` with
//! `doc.json`, `tree.json` and `pages.json`. `index.db` holds page-level FTS
//! rows used by `search_documents`; metadata lives in `manifest.json` and is
//! filtered in process. HowNet/WordNet originals under `data_dir/kb/` expand
//! keyword queries at search time.

pub mod extract;
pub mod synonyms;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{SecondsFormat, Utc};
use futures::stream::FuturesUnordered;
use futures::StreamExt;
use rusqlite::{params, Connection};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tokio_util::sync::CancellationToken;
use tracing::warn;
use xgrass_harness::host::RuntimePaths;
use xgrass_harness::llm::{
    FinishReason, GenerateOptions, LlmRuntime, Message, ModelProfile, ProviderRoute, StreamChunk,
};
use xgrass_harness::tool::ToolContext;
use xgrass_harness::tools::kb::{KbBackend, KbError};

use crate::web::{Citation, CitationCatalog};

pub use extract::{DocKind, ExtractedDocument, KbExtractor, OutlineNode, PythonExtractor};

use synonyms::Lexicon;

const DEFAULT_LIMIT: usize = 10;
const MAX_LIMIT: usize = 50;
/// Serialized character budget for one structure part.
const STRUCTURE_BUDGET: usize = 95_000;
/// Serialized character budget for one page-content response.
const PAGE_BUDGET: usize = 95_000;
const MAX_REQUESTED_PAGES: usize = 10_000;
/// Pages per generated section when a document has no outline.
const PAGES_PER_CHUNK: u32 = 10;
const SUMMARY_CONCURRENCY: usize = 3;
const SUMMARY_INPUT_CHARS: usize = 4_000;

fn next_steps<I, S>(summary: impl Into<String>, options: I) -> Value
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    json!({
        "summary": summary.into(),
        "options": options.into_iter().map(Into::into).collect::<Vec<String>>(),
    })
}

// ---------------------------------------------------------------------------
// persisted shapes

pub const DEFAULT_COLLECTION_ID: &str = "default";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Manifest {
    #[serde(default)]
    collections: Vec<CollectionRecord>,
    #[serde(default)]
    documents: Vec<DocumentRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CollectionRecord {
    id: String,
    name: String,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    updated_at: String,
}

impl CollectionRecord {
    fn default_collection() -> Self {
        let now = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        Self {
            id: DEFAULT_COLLECTION_ID.to_string(),
            name: "Default".to_string(),
            created_at: now.clone(),
            updated_at: now,
        }
    }
}

fn default_collection_id() -> String {
    DEFAULT_COLLECTION_ID.to_string()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct DocumentRecord {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default = "completed_status")]
    status: String,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    page_count: u32,
    #[serde(default)]
    metadata: BTreeMap<String, Value>,
    /// Workspace-relative source path when the document was indexed from a
    /// workspace file through the Library UI. Never an absolute path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_path: Option<String>,
    /// Personal knowledge-base collection that owns this document. Legacy
    /// records without a field belong to the stable default collection.
    #[serde(default = "default_collection_id")]
    collection_id: String,
    /// KB-relative managed copy path (`files/{doc_id}/{filename}`) saved for
    /// uploaded/replaced/artifact documents. Never an absolute path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    managed_path: Option<String>,
    /// Artifact id when this document was saved from a delivered artifact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_artifact_id: Option<String>,
}

fn completed_status() -> String {
    "completed".into()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct MetadataSchema {
    #[serde(default)]
    fields: BTreeMap<String, MetadataField>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct MetadataField {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    description: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct TreeNode {
    title: String,
    node_id: String,
    start_index: u32,
    end_index: u32,
    #[serde(default)]
    summary: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    nodes: Vec<TreeNode>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Page {
    page: u32,
    text: String,
}

struct State {
    manifest: Manifest,
    schema: MetadataSchema,
    conn: Connection,
}

/// Construction inputs for [`KbService`].
pub struct KbConfig {
    /// Application data directory (`~/.xgrass-chat`).
    pub data_dir: PathBuf,
    /// Managed Python/Node runtime used for document extraction.
    pub runtime: Arc<RuntimePaths>,
    /// Same runtime and route as the current conversation.
    pub llm: Arc<LlmRuntime>,
    pub route: ProviderRoute,
    pub profile: ModelProfile,
    /// Overridable extraction seam (tests use a fake).
    pub extractor: Arc<dyn KbExtractor>,
    /// Citation catalogue shared with the web tools for this turn.
    pub citations: Arc<Mutex<CitationCatalog>>,
}

/// Indexing input after caller-side path authorization.
pub(crate) struct IndexFileRequest {
    pub absolute_path: PathBuf,
    pub requested_name: Option<String>,
    pub metadata: Value,
    pub cancel: Option<CancellationToken>,
    pub existing_id: Option<String>,
    /// Workspace-relative source path for Library UI records.
    pub source_path: Option<String>,
    /// Target knowledge-base collection; defaults to the default collection.
    pub collection_id: Option<String>,
    /// KB-relative managed copy path when the indexed source is a managed
    /// upload/replacement.
    pub managed_path: Option<String>,
    /// Artifact id when importing a delivered artifact.
    pub source_artifact_id: Option<String>,
}

/// Shared on-disk KB state for one data root. Worker tools, compaction
/// archiving and the Library UI all obtain lightweight [`KbService`] wrappers
/// over the same `KbShared`, so there is exactly one in-memory manifest, one
/// FTS connection and one write lock per process/data root.
pub struct KbShared {
    root: PathBuf,
    state: Mutex<State>,
    lexicon: Arc<Lexicon>,
}

/// Copy a legacy `$XGRASS_HOME/kb` tree into the Knowledge app data directory.
/// Idempotent: a `.migrated` marker skips work; existing destination data is
/// never overwritten. Failures leave the source tree untouched.
pub fn migrate_legacy_kb_dir(src: &Path, dest: &Path) -> Result<(), KbError> {
    let marker = dest.join(".migrated");
    if marker.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dest.join("docs")).map_err(|error| {
        KbError::new(
            "KB_INIT_FAILED",
            format!("cannot create {}: {error}", dest.display()),
        )
    })?;
    if src.exists() && src != dest && !dest.join("manifest.json").exists() {
        copy_kb_tree(src, dest)?;
    }
    std::fs::write(&marker, b"1").map_err(|error| {
        KbError::new(
            "KB_INIT_FAILED",
            format!("cannot write {}: {error}", marker.display()),
        )
    })?;
    Ok(())
}

fn copy_kb_tree(src: &Path, dest: &Path) -> Result<(), KbError> {
    let entries = std::fs::read_dir(src).map_err(|error| {
        KbError::new(
            "KB_INIT_FAILED",
            format!("cannot read {}: {error}", src.display()),
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|error| {
            KbError::new(
                "KB_INIT_FAILED",
                format!("cannot read {}: {error}", src.display()),
            )
        })?;
        let name = entry.file_name();
        if name == ".migrated" {
            continue;
        }
        let from = entry.path();
        let to = dest.join(&name);
        let file_type = entry.file_type().map_err(|error| {
            KbError::new(
                "KB_INIT_FAILED",
                format!("cannot stat {}: {error}", from.display()),
            )
        })?;
        if file_type.is_dir() {
            std::fs::create_dir_all(&to).map_err(|error| {
                KbError::new(
                    "KB_INIT_FAILED",
                    format!("cannot create {}: {error}", to.display()),
                )
            })?;
            copy_kb_tree(&from, &to)?;
        } else {
            std::fs::copy(&from, &to).map_err(|error| {
                KbError::new(
                    "KB_INIT_FAILED",
                    format!(
                        "cannot copy {} -> {}: {error}",
                        from.display(),
                        to.display()
                    ),
                )
            })?;
        }
    }
    Ok(())
}

impl KbShared {
    /// Open (or initialize) the library under `data_dir/kb`.
    pub fn open(data_dir: &Path) -> Result<Arc<Self>, KbError> {
        Self::open_root(&data_dir.join("kb"))
    }

    /// Open the Knowledge app-owned tree, copying `$XGRASS_HOME/kb` once.
    pub fn open_with_app_migration(data_dir: &Path) -> Result<Arc<Self>, KbError> {
        let dest = data_dir
            .join("apps")
            .join("knowledge")
            .join("data")
            .join("kb");
        migrate_legacy_kb_dir(&data_dir.join("kb"), &dest)?;
        Self::open_root(&dest)
    }

    fn open_root(root: &Path) -> Result<Arc<Self>, KbError> {
        let root = root.to_path_buf();
        std::fs::create_dir_all(root.join("docs")).map_err(|error| {
            KbError::new(
                "KB_INIT_FAILED",
                format!("cannot create {}: {error}", root.display()),
            )
        })?;
        let mut manifest: Manifest = read_json(&root.join("manifest.json"))?.unwrap_or_default();
        if manifest.collections.is_empty() {
            manifest
                .collections
                .push(CollectionRecord::default_collection());
        }
        if !manifest
            .collections
            .iter()
            .any(|collection| collection.id == DEFAULT_COLLECTION_ID)
        {
            manifest
                .collections
                .insert(0, CollectionRecord::default_collection());
        }
        let mut migrated = false;
        for document in &mut manifest.documents {
            if document.collection_id.trim().is_empty() {
                document.collection_id = DEFAULT_COLLECTION_ID.to_string();
                migrated = true;
            }
            if !manifest
                .collections
                .iter()
                .any(|collection| collection.id == document.collection_id)
            {
                document.collection_id = DEFAULT_COLLECTION_ID.to_string();
                migrated = true;
            }
        }
        if migrated {
            let _ = write_json(&root.join("manifest.json"), &manifest);
        }
        let schema: MetadataSchema =
            read_json(&root.join("metadata_schema.json"))?.unwrap_or_default();
        let conn = Connection::open(root.join("index.db")).map_err(|error| {
            KbError::new(
                "KB_INIT_FAILED",
                format!("cannot open the search index: {error}"),
            )
        })?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|error| KbError::new("KB_INIT_FAILED", error.to_string()))?;
        conn.execute_batch(&format!(
            "PRAGMA journal_mode=WAL;
             PRAGMA temp_store=MEMORY;
             CREATE VIRTUAL TABLE IF NOT EXISTS docs_fts USING fts5(
                 doc_id UNINDEXED,
                 page_no UNINDEXED,
                 title,
                 summary,
                 body,
                 display_title UNINDEXED,
                 excerpt UNINDEXED,
                 tokenize='{}'
             );",
            synonyms::FTS_TOKENIZE
        ))
        .map_err(|error| {
            KbError::new(
                "KB_INIT_FAILED",
                format!("cannot create the full-text index: {error}"),
            )
        })?;
        let lexicon = Lexicon::load(&root);
        Ok(Arc::new(Self {
            root,
            state: Mutex::new(State {
                manifest,
                schema,
                conn,
            }),
            lexicon,
        }))
    }

    /// The `$XGRASS_HOME/kb` directory.
    pub fn root(&self) -> &Path {
        &self.root
    }
}

struct KbDeps {
    llm: Arc<LlmRuntime>,
    route: ProviderRoute,
    profile: ModelProfile,
    runtime: Arc<RuntimePaths>,
    extractor: Arc<dyn KbExtractor>,
    citations: Arc<Mutex<CitationCatalog>>,
}

/// Knowledge-base store and search backend. Wraps shared state plus the
/// per-caller model/extraction dependencies.
pub struct KbService {
    shared: Arc<KbShared>,
    deps: std::sync::RwLock<KbDeps>,
}

impl KbService {
    /// Open (or initialize) the library under `data_dir/kb` with its own
    /// shared state. Callers that need one process-wide KB should open one
    /// [`KbShared`] and build wrappers with [`KbService::from_shared`].
    pub fn new(config: KbConfig) -> Result<Self, KbError> {
        let shared = KbShared::open(&config.data_dir)?;
        Ok(Self::build(shared, config))
    }

    /// Build a lightweight wrapper over an existing shared KB state.
    pub fn from_shared(shared: Arc<KbShared>, config: KbConfig) -> Self {
        Self::build(shared, config)
    }

    fn build(shared: Arc<KbShared>, config: KbConfig) -> Self {
        Self {
            shared,
            deps: std::sync::RwLock::new(KbDeps {
                llm: config.llm,
                route: config.route,
                profile: config.profile,
                runtime: config.runtime,
                extractor: config.extractor,
                citations: config.citations,
            }),
        }
    }

    /// Update the model route used by future summarization and extraction
    /// calls without replacing the shared on-disk state.
    pub fn update_deps(
        &self,
        llm: Arc<LlmRuntime>,
        route: ProviderRoute,
        profile: ModelProfile,
        runtime: Arc<RuntimePaths>,
        citations: Arc<Mutex<CitationCatalog>>,
    ) {
        let mut deps = self
            .deps
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        deps.llm = llm;
        deps.route = route;
        deps.profile = profile;
        deps.runtime = runtime;
        deps.citations = citations;
    }

    pub fn update_model_deps(
        &self,
        llm: Arc<LlmRuntime>,
        route: ProviderRoute,
        profile: ModelProfile,
    ) {
        let mut deps = self
            .deps
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        deps.llm = llm;
        deps.route = route;
        deps.profile = profile;
    }

    pub fn shared(&self) -> Arc<KbShared> {
        self.shared.clone()
    }

    // ---------------------------------------------------------- collections

    /// List personal knowledge-base collections with document counts.
    pub fn list_collections(&self) -> Result<Value, KbError> {
        let state = self.shared.state.lock().expect("kb state lock");
        let mut collections: Vec<Value> = state
            .manifest
            .collections
            .iter()
            .map(|collection| {
                let count = state
                    .manifest
                    .documents
                    .iter()
                    .filter(|document| document.collection_id == collection.id)
                    .count();
                json!({
                    "id": collection.id,
                    "name": collection.name,
                    "isDefault": collection.id == DEFAULT_COLLECTION_ID,
                    "documentCount": count,
                    "createdAt": collection.created_at,
                    "updatedAt": collection.updated_at,
                })
            })
            .collect();
        collections.sort_by(|left, right| {
            let left_default = left["isDefault"].as_bool().unwrap_or(false);
            let right_default = right["isDefault"].as_bool().unwrap_or(false);
            right_default
                .cmp(&left_default)
                .then_with(|| left["id"].as_str().cmp(&right["id"].as_str()))
        });
        Ok(json!({ "success": true, "collections": collections }))
    }

    pub fn create_collection(&self, name: &str) -> Result<Value, KbError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err(KbError::invalid("collection name must be 1-80 characters"));
        }
        let mut state = self.shared.state.lock().expect("kb state lock");
        if state
            .manifest
            .collections
            .iter()
            .any(|collection| collection.name.eq_ignore_ascii_case(name))
        {
            return Err(KbError::new(
                "ALREADY_EXISTS",
                format!("collection \"{name}\" already exists"),
            ));
        }
        let now = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        let record = CollectionRecord {
            id: format!("col-{}", uuid::Uuid::new_v4().simple()),
            name: name.to_string(),
            created_at: now.clone(),
            updated_at: now,
        };
        state.manifest.collections.push(record.clone());
        if let Err(error) = write_json(&self.shared.root.join("manifest.json"), &state.manifest) {
            state.manifest.collections.pop();
            return Err(error);
        }
        Ok(json!({
            "success": true,
            "id": record.id,
            "name": record.name,
            "isDefault": false,
            "documentCount": 0,
        }))
    }

    pub fn rename_collection(&self, id: &str, name: &str) -> Result<Value, KbError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err(KbError::invalid("collection name must be 1-80 characters"));
        }
        let mut state = self.shared.state.lock().expect("kb state lock");
        if state
            .manifest
            .collections
            .iter()
            .any(|collection| collection.id != id && collection.name.eq_ignore_ascii_case(name))
        {
            return Err(KbError::new(
                "ALREADY_EXISTS",
                format!("collection \"{name}\" already exists"),
            ));
        }
        let Some(collection) = state
            .manifest
            .collections
            .iter_mut()
            .find(|collection| collection.id == id)
        else {
            return Err(KbError::new(
                "NOT_FOUND",
                format!("collection {id} not found"),
            ));
        };
        let previous_name = collection.name.clone();
        let previous_updated = collection.updated_at.clone();
        collection.name = name.to_string();
        collection.updated_at = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        let result = write_json(&self.shared.root.join("manifest.json"), &state.manifest);
        if let Err(error) = result {
            if let Some(collection) = state
                .manifest
                .collections
                .iter_mut()
                .find(|collection| collection.id == id)
            {
                collection.name = previous_name;
                collection.updated_at = previous_updated;
            }
            return Err(error);
        }
        Ok(json!({ "success": true, "id": id, "name": name }))
    }

    /// Describe what deleting one collection would affect. Non-empty
    /// collections default to moving their documents back to the default
    /// collection; the default collection itself is never deletable.
    pub fn collection_impact(&self, id: &str) -> Result<Value, KbError> {
        let state = self.shared.state.lock().expect("kb state lock");
        let Some(collection) = state
            .manifest
            .collections
            .iter()
            .find(|collection| collection.id == id)
        else {
            return Err(KbError::new(
                "NOT_FOUND",
                format!("collection {id} not found"),
            ));
        };
        let documents: Vec<Value> = state
            .manifest
            .documents
            .iter()
            .filter(|document| document.collection_id == id)
            .map(|document| json!({ "id": document.id, "name": document.name }))
            .collect();
        Ok(json!({
            "success": true,
            "id": collection.id,
            "name": collection.name,
            "isDefault": collection.id == DEFAULT_COLLECTION_ID,
            "documentCount": documents.len(),
            "documents": documents,
            "defaultTargetId": DEFAULT_COLLECTION_ID,
        }))
    }

    /// Delete a non-default collection. If it has documents, `confirm` must be
    /// true and the documents move to `move_to` (default: default collection)
    /// before the collection row disappears. Documents themselves, their ids
    /// and the search index are preserved.
    pub fn delete_collection(
        &self,
        id: &str,
        move_to: Option<&str>,
        confirm: bool,
    ) -> Result<Value, KbError> {
        if id == DEFAULT_COLLECTION_ID {
            return Err(KbError::invalid("the default collection cannot be deleted"));
        }
        let mut state = self.shared.state.lock().expect("kb state lock");
        if !state
            .manifest
            .collections
            .iter()
            .any(|collection| collection.id == id)
        {
            return Err(KbError::new(
                "NOT_FOUND",
                format!("collection {id} not found"),
            ));
        }
        let affected = state
            .manifest
            .documents
            .iter()
            .filter(|document| document.collection_id == id)
            .count();
        let target = move_to
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(DEFAULT_COLLECTION_ID);
        if target == id {
            return Err(KbError::invalid(
                "choose another collection to move documents into",
            ));
        }
        if affected > 0 && !confirm {
            return Err(KbError::new(
                "CONFIRM_REQUIRED",
                format!(
                    "collection has {affected} document(s); confirm to move them to the target collection and delete"
                ),
            ));
        }
        if !state
            .manifest
            .collections
            .iter()
            .any(|collection| collection.id == target)
        {
            return Err(KbError::new(
                "NOT_FOUND",
                format!("target collection {target} not found"),
            ));
        }
        let mut changed_docs: Vec<DocumentRecord> = Vec::new();
        let restore_memory = |state: &mut State, changed: &[DocumentRecord]| {
            for restored in changed {
                if let Some(document) = state
                    .manifest
                    .documents
                    .iter_mut()
                    .find(|document| document.id == restored.id)
                {
                    *document = restored.clone();
                }
            }
        };
        for document in &mut state.manifest.documents {
            if document.collection_id == id {
                let old = document.clone();
                document.collection_id = target.to_string();
                if let Err(error) =
                    write_json(&self.document_path(&document.id, "doc.json"), document)
                {
                    restore_memory(&mut state, &changed_docs);
                    for restored in &changed_docs {
                        let _ = write_json(&self.document_path(&restored.id, "doc.json"), restored);
                    }
                    return Err(error);
                }
                changed_docs.push(old);
            }
        }
        let removed_collection = state
            .manifest
            .collections
            .iter()
            .find(|collection| collection.id == id)
            .cloned();
        state
            .manifest
            .collections
            .retain(|collection| collection.id != id);
        if let Err(error) = write_json(&self.shared.root.join("manifest.json"), &state.manifest) {
            restore_memory(&mut state, &changed_docs);
            if let Some(collection) = removed_collection {
                state.manifest.collections.push(collection);
            }
            for restored in &changed_docs {
                let _ = write_json(&self.document_path(&restored.id, "doc.json"), restored);
            }
            return Err(error);
        }
        Ok(json!({
            "success": true,
            "id": id,
            "deleted": true,
            "movedDocuments": changed_docs.len(),
            "targetCollectionId": target,
        }))
    }

    pub fn move_document_by_id(&self, id: &str, collection_id: &str) -> Result<Value, KbError> {
        let mut state = self.shared.state.lock().expect("kb state lock");
        if !state
            .manifest
            .collections
            .iter()
            .any(|collection| collection.id == collection_id)
        {
            return Err(KbError::new(
                "NOT_FOUND",
                format!("collection {collection_id} not found"),
            ));
        }
        let Some(index) = state
            .manifest
            .documents
            .iter()
            .position(|document| document.id == id)
        else {
            return Err(KbError::new(
                "NOT_FOUND",
                format!("document {id} not found"),
            ));
        };
        let old = state.manifest.documents[index].clone();
        let mut record = old.clone();
        record.collection_id = collection_id.to_string();
        write_json(&self.document_path(id, "doc.json"), &record)?;
        state.manifest.documents[index] = record.clone();
        if let Err(error) = write_json(&self.shared.root.join("manifest.json"), &state.manifest) {
            state.manifest.documents[index] = old;
            return Err(error);
        }
        Ok(json!({ "success": true, "id": id, "collectionId": record.collection_id }))
    }

    pub fn rename_document_by_id(&self, id: &str, name: &str) -> Result<Value, KbError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 240 {
            return Err(KbError::invalid("document name must be 1-240 characters"));
        }
        self.edit_document_by_id(id, Some(name), None, None)
    }

    /// Edit a document's display name, description and/or metadata by id.
    pub fn edit_document_by_id(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
        metadata: Option<Value>,
    ) -> Result<Value, KbError> {
        let mut state = self.shared.state.lock().expect("kb state lock");
        if let Some(metadata) = &metadata {
            if !metadata.is_object() {
                return Err(KbError::invalid("metadata must be an object"));
            }
            validate_metadata(metadata, &state.schema)?;
        }
        let Some(index) = state
            .manifest
            .documents
            .iter()
            .position(|document| document.id == id)
        else {
            return Err(KbError::new(
                "NOT_FOUND",
                format!("document {id} not found"),
            ));
        };
        let old = state.manifest.documents[index].clone();
        let mut record = old.clone();
        if let Some(name) = name {
            let name = name.trim();
            if name.is_empty() || name.chars().count() > 240 {
                return Err(KbError::invalid("document name must be 1-240 characters"));
            }
            if state.manifest.documents.iter().any(|document| {
                document.id != id
                    && document.collection_id == record.collection_id
                    && document.name == name
            }) {
                return Err(KbError::new(
                    "ALREADY_EXISTS",
                    format!("document \"{name}\" already exists in this collection"),
                ));
            }
            record.name = name.to_string();
        }
        if let Some(description) = description {
            record.description = description.trim().to_string();
        }
        if let Some(metadata) = metadata {
            record.metadata = metadata_object(&metadata);
        }
        if record.name != old.name {
            let tree: Option<TreeNode> = read_json(&self.document_path(id, "tree.json"))?;
            let pages: Vec<Page> =
                read_json(&self.document_path(id, "pages.json"))?.unwrap_or_default();
            if let Some(tree) = tree {
                let _ = state
                    .conn
                    .execute("DELETE FROM docs_fts WHERE doc_id = ?1", params![id]);
                if let Err(error) = insert_fts(&state.conn, &record, &tree, &pages) {
                    let _ = insert_fts(&state.conn, &old, &tree, &pages);
                    return Err(error);
                }
            }
        }
        write_json(&self.document_path(id, "doc.json"), &record)?;
        state.manifest.documents[index] = record.clone();
        if let Err(error) = write_json(&self.shared.root.join("manifest.json"), &state.manifest) {
            state.manifest.documents[index] = old;
            return Err(error);
        }
        Ok(json!({
            "success": true,
            "id": record.id,
            "name": record.name,
            "description": record.description,
            "collectionId": record.collection_id,
            "metadata": record.metadata,
        }))
    }

    /// Validate and resolve a collection id argument (empty means default).
    fn resolve_collection_id(state: &State, requested: Option<&str>) -> Result<String, KbError> {
        let id = requested
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(DEFAULT_COLLECTION_ID);
        if state
            .manifest
            .collections
            .iter()
            .any(|collection| collection.id == id)
        {
            Ok(id.to_string())
        } else {
            Err(KbError::new(
                "NOT_FOUND",
                format!("collection {id} not found"),
            ))
        }
    }

    fn citations(&self) -> Arc<Mutex<CitationCatalog>> {
        self.deps
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .citations
            .clone()
    }

    fn runtime_paths(&self) -> Arc<RuntimePaths> {
        self.deps
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .runtime
            .clone()
    }

    fn extractor(&self) -> Arc<dyn KbExtractor> {
        self.deps
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .extractor
            .clone()
    }

    // ------------------------------------------------------------- listing

    /// Newest-first document listing.
    pub fn browse_documents(&self, offset: u64, limit: u64) -> Result<Value, KbError> {
        self.browse_documents_scoped(None, offset, limit)
    }

    /// Newest-first document listing restricted to one collection.
    pub fn browse_collection(
        &self,
        collection_id: &str,
        offset: u64,
        limit: u64,
    ) -> Result<Value, KbError> {
        self.browse_documents_scoped(Some(collection_id), offset, limit)
    }

    fn browse_documents_scoped(
        &self,
        collection_id: Option<&str>,
        offset: u64,
        limit: u64,
    ) -> Result<Value, KbError> {
        let state = self.shared.state.lock().expect("kb state lock");
        let collection = match collection_id {
            Some(id) => Some(Self::resolve_collection_id(&state, Some(id))?),
            None => None,
        };
        let mut documents: Vec<DocumentRecord> = state
            .manifest
            .documents
            .iter()
            .filter(|document| {
                collection
                    .as_deref()
                    .is_none_or(|id| document.collection_id == id)
            })
            .cloned()
            .collect();
        documents.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| right.id.cmp(&left.id))
        });
        let total = documents.len();
        let limit = clamp_limit(limit);
        let offset = offset as usize;
        let window: Vec<Value> = documents
            .iter()
            .skip(offset)
            .take(limit)
            .map(document_listing)
            .collect();
        let has_more = !window.is_empty() && offset + window.len() < total;
        Ok(json!({
            "success": true,
            "collectionId": collection,
            "documents": window,
            "total": total,
            "sort": "time",
            "next_offset": has_more.then_some(offset + window.len()),
            "has_more": has_more,
            "next_steps": if total == 0 {
                next_steps(
                    "Nothing to show",
                    vec!["Index a document with index_document to get started"],
                )
            } else {
                next_steps(
                    "Use get_document with a document name to see its details",
                    vec![
                        "Verify each document matches the user's intent before reading it",
                        "Use get_document_structure, then get_page_content for the relevant pages",
                    ],
                )
            }
        }))
    }

    // -------------------------------------------------------------- search

    /// Keyword FTS or metadata filtering and aggregation.
    pub fn search(&self, args: Value) -> Result<Value, KbError> {
        let mode = args
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("keyword");
        match mode {
            "keyword" => self.keyword_search(&args),
            "metadata" => self.metadata_search(&args),
            other => Err(KbError::invalid(format!(
                "mode must be keyword or metadata, got {other}"
            ))),
        }
    }

    fn keyword_search(&self, args: &Value) -> Result<Value, KbError> {
        let query = args
            .get("query")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|query| !query.is_empty())
            .ok_or_else(|| KbError::invalid("query is required in keyword mode"))?;
        let limit = clamp_limit(args.get("limit").and_then(Value::as_u64).unwrap_or(10));
        let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let Some(match_expr) = synonyms::match_query(query, &self.shared.lexicon) else {
            return Ok(empty_keyword_result(query));
        };
        let state = self.shared.state.lock().expect("kb state lock");
        let collection = args
            .get("collectionId")
            .or_else(|| args.get("collection_id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| Self::resolve_collection_id(&state, Some(value)))
            .transpose()?;
        let mut statement = state
            .conn
            .prepare(
                "SELECT doc_id, page_no, display_title, excerpt,
                        bm25(docs_fts, 0.0, 0.0, 6.0, 3.0, 1.0, 0.0, 0.0) AS score
                 FROM docs_fts
                 WHERE docs_fts MATCH ?1
                 ORDER BY score
                 LIMIT 2000",
            )
            .map_err(|error| KbError::new("SEARCH_FAILED", error.to_string()))?;
        let rows = statement
            .query_map(params![match_expr], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, f64>(4)?,
                ))
            })
            .map_err(|error| KbError::new("SEARCH_FAILED", error.to_string()))?;

        let by_id: HashMap<&str, &DocumentRecord> = state
            .manifest
            .documents
            .iter()
            .map(|document| (document.id.as_str(), document))
            .collect();
        let citations_catalog = self.citations();
        let mut catalog = citations_catalog
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut cited: Vec<usize> = Vec::new();
        let mut grouped: BTreeMap<String, (f64, Vec<Value>)> = BTreeMap::new();
        let mut rank: Vec<(String, f64)> = Vec::new();
        for row in rows {
            let (doc_id, page_no, title, excerpt, score) =
                row.map_err(|error| KbError::new("SEARCH_FAILED", error.to_string()))?;
            let Some(document) = by_id.get(doc_id.as_str()) else {
                continue;
            };
            if collection
                .as_deref()
                .is_some_and(|id| document.collection_id != id)
            {
                continue;
            }
            let entry = grouped.entry(doc_id.clone()).or_insert_with(|| {
                rank.push((doc_id.clone(), score));
                (score, Vec::new())
            });
            if entry.0 > score {
                entry.0 = score;
            }
            if entry.1.len() < 5 {
                let snippet = synonyms::human_snippet(&excerpt, query);
                let title_path = vec![title.clone()];
                entry.1.push(json!({
                    "page": page_no,
                    "pageNo": page_no,
                    "id": doc_id,
                    "title": title,
                    "filename": document.name,
                    "docId": doc_id,
                    "titlePath": title_path,
                    "snippet": snippet,
                }));
            }
        }
        rank.sort_by(|left, right| {
            left.1
                .partial_cmp(&right.1)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let total = rank.len();
        let window: Vec<String> = rank
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|(doc_id, _)| doc_id)
            .collect();
        let documents: Vec<Value> = window
            .iter()
            .filter_map(|doc_id| {
                let document = by_id.get(doc_id.as_str())?;
                let (_, matches) = grouped.get(doc_id)?;
                let mut matches = matches.clone();
                for entry in &mut matches {
                    let Some(object) = entry.as_object_mut() else {
                        continue;
                    };
                    let page_no = object
                        .get("pageNo")
                        .and_then(Value::as_u64)
                        .unwrap_or_default() as u32;
                    let title = object
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let title_path = vec![title];
                    let snippet = object
                        .get("snippet")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let index = catalog.register_kb(
                        doc_id.as_str(),
                        page_no,
                        &document.name,
                        &title_path,
                        &snippet,
                    );
                    if !cited.contains(&index) {
                        cited.push(index);
                    }
                    object.insert("index".into(), json!(index));
                    object.insert("kind".into(), json!("kb"));
                }
                let mut item = document_listing(document);
                if let Some(object) = item.as_object_mut() {
                    object.insert("matches".into(), Value::Array(matches));
                }
                Some(item)
            })
            .collect();
        let citations: Vec<Value> = cited
            .iter()
            .filter_map(|index| catalog.entry(*index).map(Citation::to_json))
            .collect();
        let has_more = !documents.is_empty() && offset + documents.len() < total;
        let empty_option = if self.shared.lexicon.is_empty() {
            "Try different keywords; no synonym dictionary is active, so only exact tokens were searched"
        } else {
            "Try different keywords or synonyms; the search already expanded HowNet/WordNet near-synonyms once"
        };
        Ok(json!({
            "success": true,
            "mode": "keyword",
            "query": query,
            "documents": documents,
            "citations": citations,
            "total": total,
            "next_offset": has_more.then_some(offset + documents.len()),
            "has_more": has_more,
            "next_steps": if total == 0 {
                next_steps(
                    "No matching pages",
                    vec![
                        empty_option,
                        "Use browse_documents to confirm the document is in the library",
                        "Index the document with index_document if it is missing",
                    ],
                )
            } else {
                next_steps(
                    "Use get_document_structure then get_page_content to read the matching pages",
                    vec![
                        "Open the document with get_document to see its metadata",
                        "Search again with different wording if these matches miss the intent",
                    ],
                )
            }
        }))
    }

    fn metadata_search(&self, args: &Value) -> Result<Value, KbError> {
        let limit = clamp_limit(args.get("limit").and_then(Value::as_u64).unwrap_or(10));
        let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let sort = parse_sort(args.get("sort"))?;
        let filter = args
            .get("metadata_filter")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let group_by: Vec<String> = args
            .get("group_by")
            .and_then(Value::as_array)
            .map(|fields| {
                fields
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|field| !field.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let state = self.shared.state.lock().expect("kb state lock");
        let collection = args
            .get("collectionId")
            .or_else(|| args.get("collection_id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| Self::resolve_collection_id(&state, Some(value)))
            .transpose()?;
        let aggregates = parse_aggregates(args.get("aggregates"), &state.schema)?;
        let mut documents: Vec<&DocumentRecord> = Vec::new();
        for document in &state.manifest.documents {
            if collection
                .as_deref()
                .is_some_and(|id| document.collection_id != id)
            {
                continue;
            }
            if matches_filter(&filter, &document.metadata)? {
                documents.push(document);
            }
        }
        if group_by.is_empty() {
            documents.sort_by(|left, right| {
                if sort == Some(1) {
                    left.created_at.cmp(&right.created_at)
                } else {
                    right.created_at.cmp(&left.created_at)
                }
            });
            let total = documents.len();
            let window: Vec<Value> = documents
                .iter()
                .skip(offset)
                .take(limit)
                .map(|document| document_listing(document))
                .collect();
            let has_more = !window.is_empty() && offset + window.len() < total;
            return Ok(json!({
                "success": true,
                "mode": "metadata",
                "documents": window,
                "total": total,
                "next_offset": has_more.then_some(offset + window.len()),
                "has_more": has_more,
                "next_steps": next_steps(
                    "Use group_by with aggregates to summarize these documents by field",
                    vec![
                        "Call get_metadata_schema to confirm the declared fields",
                        "Use get_document_structure and get_page_content to read a document",
                    ],
                )
            }));
        }

        let mut groups: BTreeMap<Vec<String>, (Map<String, Value>, Vec<&DocumentRecord>)> =
            BTreeMap::new();
        for document in documents {
            let mut keys = Vec::with_capacity(group_by.len());
            let mut key_object = Map::new();
            for field in &group_by {
                let (raw, display) = group_key(document, field);
                keys.push(raw);
                key_object.insert(field.clone(), display);
            }
            groups
                .entry(keys)
                .or_insert_with(|| (key_object, Vec::new()))
                .1
                .push(document);
        }
        let total_groups = groups.len();
        let mut output = Vec::new();
        for (_, (keys, members)) in groups {
            let count = members.len();
            let mut sums = Map::new();
            let mut avgs = Map::new();
            for field in &aggregates.sums {
                let sum: f64 = members
                    .iter()
                    .map(|document| numeric_field(document, field).unwrap_or(0.0))
                    .sum();
                sums.insert(field.clone(), json!(sum));
            }
            for field in &aggregates.avgs {
                let values: Vec<f64> = members
                    .iter()
                    .filter_map(|document| numeric_field(document, field))
                    .collect();
                let average = if values.is_empty() {
                    Value::Null
                } else {
                    json!(values.iter().sum::<f64>() / values.len() as f64)
                };
                avgs.insert(field.clone(), average);
            }
            let mut group = Map::new();
            group.insert("keys".into(), Value::Object(keys));
            group.insert("count".into(), json!(count));
            if !sums.is_empty() {
                group.insert("sums".into(), Value::Object(sums));
            }
            if !avgs.is_empty() {
                group.insert("avgs".into(), Value::Object(avgs));
            }
            output.push(Value::Object(group));
        }
        if sort == Some(-1) {
            output.reverse();
        }
        let window: Vec<Value> = output.into_iter().skip(offset).take(limit).collect();
        let has_more = !window.is_empty() && offset + window.len() < total_groups;
        Ok(json!({
            "success": true,
            "mode": "metadata",
            "group_by": group_by,
            "groups": window,
            "total_groups": total_groups,
            "next_offset": has_more.then_some(offset + window.len()),
            "has_more": has_more,
            "next_steps": next_steps(
                "Filter one group with metadata_filter to list its documents",
                vec![
                    "Use offset/next_offset to page through groups",
                    "Call get_metadata_schema to confirm the declared fields",
                ],
            )
        }))
    }

    // ------------------------------------------------------------ metadata

    /// Current metadata field declarations.
    pub fn metadata_schema(&self) -> Result<Value, KbError> {
        let state = self.shared.state.lock().expect("kb state lock");
        Ok(json!({
            "success": true,
            "fields": state.schema.fields,
            "next_steps": if state.schema.fields.is_empty() {
                next_steps(
                    "No metadata schema is declared yet",
                    vec!["Declare fields with set_metadata_schema before indexing documents with metadata"],
                )
            } else {
                next_steps(
                    "Use these fields in metadata_filter or group_by",
                    vec!["Pass matching metadata when indexing a document"],
                )
            }
        }))
    }

    /// Declare or replace the metadata fields and prune invalid document values.
    pub fn set_metadata_schema(&self, fields: Value) -> Result<Value, KbError> {
        let schema = parse_metadata_schema(&fields)?;

        let mut state = self.shared.state.lock().expect("kb state lock");
        state.schema = schema.clone();
        write_json(&self.shared.root.join("metadata_schema.json"), &schema)?;
        let mut updated = 0usize;
        for document in &mut state.manifest.documents {
            let before = document.metadata.clone();
            document
                .metadata
                .retain(|key, value| schema_accepts(&schema, key, value));
            if document.metadata != before {
                updated += 1;
                write_json(&self.document_path(&document.id, "doc.json"), document)?;
            }
        }
        if updated > 0 {
            write_json(&self.shared.root.join("manifest.json"), &state.manifest)?;
        }
        Ok(json!({
            "success": true,
            "fields": state.schema.fields,
            "updated_documents": updated,
            "next_steps": next_steps(
                "Metadata schema saved",
                vec!["Pass metadata with these fields when indexing documents"],
            )
        }))
    }

    // ------------------------------------------------------------ documents

    /// One document's details.
    pub fn get_document(&self, doc_name: &str) -> Result<Value, KbError> {
        let state = self.shared.state.lock().expect("kb state lock");
        let document = find_document(&state.manifest, doc_name)?;
        Ok(json!({
            "success": true,
            "id": document.id,
            "name": document.name,
            "description": document.description,
            "status": document.status,
            "created_at": document.created_at,
            "page_count": document.page_count,
            "metadata": document.metadata,
            "next_steps": if document.page_count > 20 {
                next_steps(
                    "This is a larger document; explore its structure first",
                    vec![
                        format!("Call get_document_structure(doc_name: \"{}\")", document.name),
                        "Then pass targeted page numbers to get_page_content".to_string(),
                    ],
                )
            } else {
                next_steps(
                    "This is a short document",
                    vec![
                        format!("Call get_document_structure(doc_name: \"{}\")", document.name),
                        format!(
                            "Then read pages 1-{} with get_page_content",
                            document.page_count.max(1)
                        ),
                    ],
                )
            }
        }))
    }

    /// A document's outline, split into parts when large (by display name).
    pub fn document_structure(&self, doc_name: &str, part: u64) -> Result<Value, KbError> {
        let document = {
            let state = self.shared.state.lock().expect("kb state lock");
            clone_document(&state.manifest, doc_name)?
        };
        self.document_structure_of(&document, part)
    }

    /// A document's outline by stable document id.
    pub fn document_structure_by_id(&self, id: &str, part: u64) -> Result<Value, KbError> {
        let document = {
            let state = self.shared.state.lock().expect("kb state lock");
            clone_document_by_id(&state.manifest, id)?
        };
        self.document_structure_of(&document, part)
    }

    fn document_structure_of(
        &self,
        document: &DocumentRecord,
        part: u64,
    ) -> Result<Value, KbError> {
        let tree: TreeNode = read_json(&self.document_path(&document.id, "tree.json"))?
            .ok_or_else(|| KbError::new("DOCUMENT_CORRUPT", "the document outline is missing"))?;
        let parts = structure_parts(&tree);
        let total_parts = parts.len().max(1);
        let current = (part.max(1) as usize).min(total_parts);
        let structure = parts
            .get(current.saturating_sub(1))
            .cloned()
            .unwrap_or_else(|| structure_value(&tree));
        if total_parts == 1 {
            return Ok(json!({
                "success": true,
                "doc_name": document.name,
                "structure": structure,
                "next_steps": next_steps(
                    "Document structure retrieved",
                    vec!["Use get_page_content to extract specific pages"],
                )
            }));
        }
        Ok(json!({
            "success": true,
            "doc_name": document.name,
            "total_parts": total_parts,
            "structure": structure,
            "pagination": {
                "part": current,
                "total_parts": total_parts,
                "has_more": current < total_parts,
            },
            "next_steps": if current < total_parts {
                next_steps(
                    format!("Showing part {current} of {total_parts}"),
                    vec![
                        format!("Request the next part with part: {}", current + 1),
                        format!("Jump to the last part with part: {total_parts}"),
                    ],
                )
            } else {
                next_steps(
                    "All outline parts retrieved",
                    vec!["Use get_page_content to extract specific pages"],
                )
            }
        }))
    }

    /// Page text for a page specification (by display name).
    pub fn page_content(&self, doc_name: &str, pages: &str) -> Result<Value, KbError> {
        let document = {
            let state = self.shared.state.lock().expect("kb state lock");
            clone_document(&state.manifest, doc_name)?
        };
        self.page_content_of(&document, pages)
    }

    /// Page text for a page specification by stable document id.
    pub fn page_content_by_id(&self, id: &str, pages: &str) -> Result<Value, KbError> {
        let document = {
            let state = self.shared.state.lock().expect("kb state lock");
            clone_document_by_id(&state.manifest, id)?
        };
        self.page_content_of(&document, pages)
    }

    fn page_content_of(&self, document: &DocumentRecord, pages: &str) -> Result<Value, KbError> {
        let requested = parse_page_spec(pages)?;
        let pages: Vec<Page> =
            read_json(&self.document_path(&document.id, "pages.json"))?.unwrap_or_default();
        let tree: Option<TreeNode> = read_json(&self.document_path(&document.id, "tree.json"))?;
        let max_page = pages.len() as u32;
        if max_page == 0 {
            return Err(KbError::new(
                "DOCUMENT_CORRUPT",
                "the document has no pages",
            ));
        }
        let out_of_range: Vec<u32> = requested
            .iter()
            .copied()
            .filter(|page| *page > max_page)
            .collect();
        let valid: Vec<u32> = requested
            .iter()
            .copied()
            .filter(|page| *page <= max_page)
            .collect();
        if valid.is_empty() {
            return Err(KbError::invalid(format!(
                "all requested pages are out of range; the document has {max_page} pages"
            )));
        }
        let by_page: HashMap<u32, &Page> = pages.iter().map(|page| (page.page, page)).collect();
        let citations_catalog = self.citations();
        let mut catalog = citations_catalog
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut cited: Vec<usize> = Vec::new();
        let mut content = Vec::new();
        let mut included = Vec::new();
        let mut remaining = Vec::new();
        let mut budget = PAGE_BUDGET;
        for page in &valid {
            let text = by_page
                .get(page)
                .map(|entry| entry.text.as_str())
                .unwrap_or("Page content not available");
            let size = text.chars().count() + 40;
            if content.is_empty() || budget >= size {
                let title_path = tree
                    .as_ref()
                    .map(|tree| title_path_for_page(tree, *page))
                    .unwrap_or_default();
                let snippet: String = text.chars().take(400).collect();
                let index =
                    catalog.register_kb(&document.id, *page, &document.name, &title_path, &snippet);
                if !cited.contains(&index) {
                    cited.push(index);
                }
                content.push(json!({
                    "page": page,
                    "pageNo": page,
                    "index": index,
                    "kind": "kb",
                    "filename": document.name,
                    "docId": document.id,
                    "titlePath": title_path,
                    "text": text,
                }));
                included.push(*page);
                budget = budget.saturating_sub(size);
            } else {
                remaining.push(*page);
            }
        }
        let citations: Vec<Value> = cited
            .iter()
            .filter_map(|index| catalog.entry(*index).map(Citation::to_json))
            .collect();
        let mut options: Vec<String> = Vec::new();
        if !remaining.is_empty() {
            options.push(format!(
                "Request the remaining pages: {}",
                format_page_spec(&remaining)
            ));
        }
        if !out_of_range.is_empty() {
            options.push(format!(
                "The document has {max_page} pages; request pages 1-{max_page}"
            ));
        }
        options.push("Use get_document_structure to understand the organization".into());
        let summary = if remaining.is_empty() && out_of_range.is_empty() {
            format!(
                "Retrieved content for {} page{}",
                content.len(),
                if content.len() == 1 { "" } else { "s" }
            )
        } else {
            format!(
                "Retrieved {} of {} requested pages",
                included.len(),
                requested.len()
            )
        };
        Ok(json!({
            "success": true,
            "doc_name": document.name,
            "total_pages": max_page,
            "requested_pages": format_page_spec(&requested),
            "returned_pages": format_page_spec(&included),
            "content": content,
            "citations": citations,
            "next_steps": next_steps(summary, options),
        }))
    }

    // ------------------------------------------------------------ ingestion

    /// Extract, summarize, and index one file through the calling tool's host
    /// permission checks. Core-level callers (Library UI, reindex) use
    /// [`KbService::index_file`] only after applying their own workspace file
    /// boundary checks.
    pub async fn index_document(&self, ctx: &ToolContext, args: Value) -> Result<Value, KbError> {
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .ok_or_else(|| KbError::invalid("path must be a non-empty string"))?;
        let kind = DocKind::from_path(Path::new(path)).ok_or_else(|| {
            KbError::invalid(format!(
                "unsupported document type for {path}; use PDF, Markdown, text, DOCX, or PPTX"
            ))
        })?;
        let metadata = args.get("metadata").cloned().unwrap_or_else(|| json!({}));
        {
            let state = self.shared.state.lock().expect("kb state lock");
            validate_metadata(&metadata, &state.schema)?;
        }
        let requested_name = args
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        let absolute = ctx.host.absolute_path(path);
        let file_info = ctx.host.file_info(path).await.map_err(|error| {
            KbError::new(
                "DOCUMENT_NOT_FOUND",
                format!("cannot read {path}: {}", error.message),
            )
        })?;
        if !file_info.is_file {
            return Err(KbError::invalid(format!("{path} is not a file")));
        }
        let _ = kind;
        let collection_id = args
            .get("collectionId")
            .or_else(|| args.get("collection_id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        self.index_file(IndexFileRequest {
            absolute_path: absolute,
            requested_name,
            metadata,
            cancel: ctx.cancel.clone(),
            existing_id: None,
            source_path: None,
            collection_id,
            managed_path: None,
            source_artifact_id: None,
        })
        .await
    }

    /// Shared authorized indexing entry. The caller has already validated the
    /// absolute path against its trust boundary (tool host or workspace).
    /// When `existing_id` is set the document id and display name are kept and
    /// the old files/index are only replaced after extraction and summaries
    /// succeed; a concurrent delete wins and the late write does not resurrect
    /// the record.
    pub(crate) async fn index_file(&self, request: IndexFileRequest) -> Result<Value, KbError> {
        let kind = DocKind::from_path(&request.absolute_path).ok_or_else(|| {
            KbError::invalid(format!(
                "unsupported document type for {}; use PDF, Markdown, text, DOCX, or PPTX",
                request.absolute_path.display()
            ))
        })?;
        let metadata = match request.metadata {
            Value::Null => json!({}),
            value => value,
        };
        if !metadata.is_object() {
            return Err(KbError::invalid("metadata must be an object"));
        }
        let collection_id = {
            let state = self.shared.state.lock().expect("kb state lock");
            validate_metadata(&metadata, &state.schema)?;
            Self::resolve_collection_id(&state, request.collection_id.as_deref())?
        };
        let requested_name = request
            .requested_name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| {
                request
                    .absolute_path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "document".into())
            });
        let (extractor, runtime_paths) = (self.extractor(), self.runtime_paths());
        let extracted = extractor
            .extract(&request.absolute_path, kind, &runtime_paths)
            .await
            .map_err(|error| {
                if error.code == "DOCUMENT_EXTRACT_FAILED" || error.code == "RUNTIME_UNAVAILABLE" {
                    KbError::new("EXTRACT_FAILED", error.message)
                } else {
                    error
                }
            })?;
        let cancel = request.cancel.clone();
        let (pages, mut tree) = match kind {
            DocKind::Markdown | DocKind::Text => {
                let text = extracted.text.unwrap_or_default();
                if text.trim().is_empty() {
                    return Err(KbError::invalid(format!(
                        "{} contains no extractable text",
                        kind.label()
                    )));
                }
                build_markdown_tree(&requested_name, &text)
            }
            _ => {
                let pages: Vec<Page> = extracted
                    .pages
                    .into_iter()
                    .enumerate()
                    .map(|(index, text)| Page {
                        page: index as u32 + 1,
                        text,
                    })
                    .collect();
                if pages.iter().all(|page| page.text.trim().is_empty()) {
                    return Err(KbError::invalid(format!(
                        "{} contains no extractable text",
                        kind.label()
                    )));
                }
                let tree = if kind == DocKind::Pdf {
                    build_pdf_tree(&requested_name, pages.len() as u32, &extracted.outline)
                } else {
                    build_chunk_tree(&requested_name, pages.len() as u32)
                };
                (pages, tree)
            }
        };
        let description = self
            .describe_document(&requested_name, &pages, cancel.clone())
            .await;
        assign_node_ids(&mut tree);
        tree.summary = description.clone();
        let tasks = summary_tasks(&tree, &pages);
        let summaries = self.summarize_nodes(tasks, cancel).await?;
        apply_summaries(&mut tree, &summaries);
        tree.summary = description.clone();

        let page_count = pages.len() as u32;

        let mut state = self.shared.state.lock().expect("kb state lock");
        validate_metadata(&metadata, &state.schema)?;
        let (id, name) = if let Some(existing_id) = request.existing_id.as_deref() {
            self.replace_document(
                &mut state,
                existing_id,
                &pages,
                &tree,
                description,
                &metadata,
                request.source_path.clone(),
                request.managed_path.clone(),
                request.source_artifact_id.clone(),
            )?
        } else {
            self.persist_document(
                &mut state,
                &requested_name,
                &pages,
                &tree,
                description,
                &metadata,
                request.source_path.clone(),
                &collection_id,
                request.managed_path.clone(),
                request.source_artifact_id.clone(),
            )?
        };
        Ok(json!({
            "success": true,
            "id": id,
            "name": name,
            "description": tree.summary,
            "status": "completed",
            "page_count": page_count,
            "metadata": metadata_object(&metadata),
            "next_steps": next_steps(
                "Document indexed and ready",
                vec![
                    format!("Call get_document_structure(doc_name: \"{name}\")"),
                    "Then read targeted pages with get_page_content".to_string(),
                ],
            )
        }))
    }

    /// Index a markdown body that did not come from a workspace file.
    ///
    /// Used by compaction archiving: headings build the tree exactly like
    /// `index_document`, but no extraction, description, or per-node summaries
    /// run because the body was already summarized. An empty metadata schema
    /// is filled with the archive keys so the records can be stored.
    pub fn index_markdown(
        &self,
        name: &str,
        markdown: &str,
        metadata: Value,
    ) -> Result<Value, KbError> {
        let name = name.trim();
        let name = if name.is_empty() { "compaction" } else { name };
        if markdown.trim().is_empty() {
            return Err(KbError::invalid("markdown must contain text"));
        }
        let metadata = match metadata {
            Value::Null => json!({}),
            value => value,
        };
        let description = markdown_summary(markdown);
        let (pages, mut tree) = build_markdown_tree(name, markdown);
        assign_node_ids(&mut tree);
        tree.summary = description.clone();
        let mut state = self.shared.state.lock().expect("kb state lock");
        if state.schema.fields.is_empty() {
            if let Some(object) = metadata.as_object() {
                for key in object.keys() {
                    state.schema.fields.insert(
                        key.clone(),
                        MetadataField {
                            kind: "string".into(),
                            description: String::new(),
                        },
                    );
                }
                if !state.schema.fields.is_empty() {
                    write_json(
                        &self.shared.root.join("metadata_schema.json"),
                        &state.schema,
                    )?;
                }
            }
        }
        validate_metadata(&metadata, &state.schema)?;
        let page_count = pages.len() as u32;
        let (id, name) = self.persist_document(
            &mut state,
            name,
            &pages,
            &tree,
            description.clone(),
            &metadata,
            None,
            DEFAULT_COLLECTION_ID,
            None,
            None,
        )?;
        Ok(json!({
            "success": true,
            "id": id,
            "name": name,
            "description": description,
            "status": "completed",
            "page_count": page_count,
            "metadata": metadata_object(&metadata),
        }))
    }

    /// Write one finished tree to disk, the manifest, and the FTS index.
    #[allow(clippy::too_many_arguments)]
    fn persist_document(
        &self,
        state: &mut State,
        requested_name: &str,
        pages: &[Page],
        tree: &TreeNode,
        description: String,
        metadata: &Value,
        source_path: Option<String>,
        collection_id: &str,
        managed_path: Option<String>,
        source_artifact_id: Option<String>,
    ) -> Result<(String, String), KbError> {
        let id = format!("kb-{}", uuid::Uuid::new_v4());
        let created_at = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        let page_count = pages.len() as u32;
        let name = unique_name_in_collection(&state.manifest, requested_name, collection_id);
        let record = DocumentRecord {
            id: id.clone(),
            name: name.clone(),
            description,
            status: completed_status(),
            created_at,
            page_count,
            metadata: metadata_object(metadata),
            source_path,
            collection_id: collection_id.to_string(),
            managed_path,
            source_artifact_id,
        };
        let dir = self.shared.root.join("docs").join(&id);
        std::fs::create_dir_all(&dir).map_err(|error| {
            KbError::new(
                "KB_WRITE_FAILED",
                format!("cannot create {}: {error}", dir.display()),
            )
        })?;
        if let Err(error) = write_json(&dir.join("pages.json"), &pages)
            .and_then(|_| write_json(&dir.join("tree.json"), tree))
            .and_then(|_| write_json(&dir.join("doc.json"), &record))
        {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(error);
        }
        insert_fts(&state.conn, &record, tree, pages)?;
        state.manifest.documents.push(record);
        if let Err(error) = write_json(&self.shared.root.join("manifest.json"), &state.manifest) {
            state.manifest.documents.pop();
            let _ = state
                .conn
                .execute("DELETE FROM docs_fts WHERE doc_id = ?1", params![id]);
            let _ = std::fs::remove_dir_all(&dir);
            return Err(error);
        }
        Ok((id, name))
    }

    /// Replace one existing document keeping its opaque id and display name.
    /// New files are staged first so extraction/summary/index failures leave
    /// the old document, outline and pages intact.
    #[allow(clippy::too_many_arguments)]
    fn replace_document(
        &self,
        state: &mut State,
        id: &str,
        pages: &[Page],
        tree: &TreeNode,
        description: String,
        metadata: &Value,
        source_path: Option<String>,
        managed_path: Option<String>,
        source_artifact_id: Option<String>,
    ) -> Result<(String, String), KbError> {
        let Some(index) = state
            .manifest
            .documents
            .iter()
            .position(|document| document.id == id)
        else {
            return Err(KbError::new(
                "NOT_FOUND",
                format!("document {id} no longer exists"),
            ));
        };
        let existing = state.manifest.documents[index].clone();
        let record = DocumentRecord {
            id: existing.id.clone(),
            name: existing.name.clone(),
            description,
            status: completed_status(),
            created_at: existing.created_at.clone(),
            page_count: pages.len() as u32,
            metadata: metadata_object(metadata),
            source_path: source_path.or(existing.source_path.clone()),
            collection_id: existing.collection_id.clone(),
            managed_path: managed_path.or(existing.managed_path.clone()),
            source_artifact_id: source_artifact_id.or(existing.source_artifact_id.clone()),
        };
        let docs_root = self.shared.root.join("docs");
        std::fs::create_dir_all(&docs_root).map_err(|error| {
            KbError::new(
                "KB_WRITE_FAILED",
                format!("cannot create {}: {error}", docs_root.display()),
            )
        })?;
        let temp = docs_root.join(format!(".new-{id}-{}", uuid::Uuid::new_v4().simple()));
        let target = docs_root.join(id);
        let backup = docs_root.join(format!(".old-{id}-{}", uuid::Uuid::new_v4().simple()));
        let write_staged = || -> Result<(), KbError> {
            std::fs::create_dir_all(&temp).map_err(|error| {
                KbError::new(
                    "KB_WRITE_FAILED",
                    format!("cannot create {}: {error}", temp.display()),
                )
            })?;
            write_json(&temp.join("pages.json"), &pages)?;
            write_json(&temp.join("tree.json"), tree)?;
            write_json(&temp.join("doc.json"), &record)?;
            Ok(())
        };
        if let Err(error) = write_staged() {
            let _ = std::fs::remove_dir_all(&temp);
            return Err(error);
        }
        // Capture the previous files for rollback if FTS/manifest commit fails.
        let old_tree: Option<TreeNode> = read_json(&target.join("tree.json"))?;
        let old_pages: Vec<Page> = read_json(&target.join("pages.json"))?.unwrap_or_default();
        let had_target = target.exists();
        let restore_files = || {
            let _ = std::fs::remove_dir_all(&target);
            if had_target {
                let _ = std::fs::rename(&backup, &target);
            }
        };
        if had_target {
            if let Err(error) = std::fs::rename(&target, &backup) {
                let _ = std::fs::remove_dir_all(&temp);
                return Err(KbError::new(
                    "KB_WRITE_FAILED",
                    format!("cannot stage existing document: {error}"),
                ));
            }
        }
        if let Err(error) = std::fs::rename(&temp, &target) {
            restore_files();
            let _ = std::fs::remove_dir_all(&temp);
            return Err(KbError::new(
                "KB_WRITE_FAILED",
                format!("cannot commit document files: {error}"),
            ));
        }
        let fts_result = (|| -> Result<(), KbError> {
            let tx = state
                .conn
                .unchecked_transaction()
                .map_err(|error| KbError::new("KB_WRITE_FAILED", error.to_string()))?;
            tx.execute("DELETE FROM docs_fts WHERE doc_id = ?1", params![id])
                .map_err(|error| KbError::new("KB_WRITE_FAILED", error.to_string()))?;
            insert_fts(&tx, &record, tree, pages)?;
            tx.commit()
                .map_err(|error| KbError::new("KB_WRITE_FAILED", error.to_string()))
        })();
        if let Err(error) = fts_result {
            restore_files();
            return Err(error);
        }
        state.manifest.documents[index] = record.clone();
        if let Err(error) = write_json(&self.shared.root.join("manifest.json"), &state.manifest) {
            state.manifest.documents[index] = existing.clone();
            restore_files();
            let _ = state
                .conn
                .execute("DELETE FROM docs_fts WHERE doc_id = ?1", params![id]);
            if let Some(old_tree) = old_tree {
                let _ = insert_fts(&state.conn, &existing, &old_tree, &old_pages);
            }
            return Err(error);
        }
        if had_target {
            let _ = std::fs::remove_dir_all(&backup);
        }
        if let Some(old_managed) = existing.managed_path.as_ref() {
            if record.managed_path.as_deref() != Some(old_managed.as_str()) {
                let old_path = self.shared.root.join(old_managed);
                let _ = std::fs::remove_file(&old_path);
                if let Some(parent) = old_path.parent() {
                    let _ = std::fs::remove_dir(parent);
                }
            }
        }
        Ok((id.to_string(), record.name))
    }

    // --------------------------------------------------- id-based UI surface

    /// One document's details by stable id.
    pub fn document_by_id(&self, id: &str) -> Result<Value, KbError> {
        let state = self.shared.state.lock().expect("kb state lock");
        let document = find_document_by_id(&state.manifest, id)?;
        Ok(json!({
            "success": true,
            "id": document.id,
            "name": document.name,
            "description": document.description,
            "status": document.status,
            "created_at": document.created_at,
            "page_count": document.page_count,
            "metadata": document.metadata,
            "collectionId": document.collection_id,
            "source": document.source_path,
            "managed": document.managed_path.is_some(),
            "managedAvailable": document
                .managed_path
                .as_ref()
                .is_some_and(|path| self.shared.root.join(path).is_file()),
            "sourceArtifactId": document.source_artifact_id,
            "sourceAvailable": document.managed_path.as_ref().is_some_and(|path| self.shared.root.join(path).is_file())
                || document.source_path.is_some(),
        }))
    }

    /// KB-relative managed copy path for one document, when it has one.
    pub fn managed_path_by_id(&self, id: &str) -> Result<Option<String>, KbError> {
        let state = self.shared.state.lock().expect("kb state lock");
        Ok(find_document_by_id(&state.manifest, id)?
            .managed_path
            .clone())
    }

    /// Validated absolute path of a document's managed copy inside the KB root.
    pub fn managed_absolute_for_id(&self, id: &str) -> Result<PathBuf, KbError> {
        let managed = self
            .managed_path_by_id(id)?
            .ok_or_else(|| KbError::new("SOURCE_UNAVAILABLE", "document has no managed copy"))?;
        let path = self.shared.root.join(&managed);
        let root_canon =
            std::fs::canonicalize(&self.shared.root).unwrap_or_else(|_| self.shared.root.clone());
        let canon = std::fs::canonicalize(&path).map_err(|_| {
            KbError::new(
                "SOURCE_UNAVAILABLE",
                "managed copy is missing; replace the document with a new file",
            )
        })?;
        if !canon.starts_with(&root_canon) {
            return Err(KbError::new(
                "SOURCE_UNAVAILABLE",
                "managed copy escapes the KB root",
            ));
        }
        if !canon.is_file() {
            return Err(KbError::new(
                "SOURCE_UNAVAILABLE",
                "managed copy is not a regular file",
            ));
        }
        Ok(canon)
    }

    /// Update one document's metadata by id, validating against the schema.
    pub fn update_metadata_by_id(&self, id: &str, metadata: Value) -> Result<Value, KbError> {
        if !metadata.is_object() {
            return Err(KbError::invalid("metadata must be an object"));
        }
        let mut state = self.shared.state.lock().expect("kb state lock");
        validate_metadata(&metadata, &state.schema)?;
        let Some(index) = state
            .manifest
            .documents
            .iter()
            .position(|document| document.id == id)
        else {
            return Err(KbError::new(
                "NOT_FOUND",
                format!("document {id} not found"),
            ));
        };
        let old = state.manifest.documents[index].clone();
        let mut record = old.clone();
        record.metadata = metadata_object(&metadata);
        write_json(&self.document_path(id, "doc.json"), &record)?;
        state.manifest.documents[index] = record.clone();
        if let Err(error) = write_json(&self.shared.root.join("manifest.json"), &state.manifest) {
            state.manifest.documents[index] = old;
            return Err(error);
        }
        Ok(json!({
            "success": true,
            "id": record.id,
            "name": record.name,
            "metadata": record.metadata,
        }))
    }

    /// Delete one document by id. Only KB records and the search index are
    /// removed; source files are never touched.
    pub fn delete_document_by_id(&self, id: &str) -> Result<Value, KbError> {
        let mut state = self.shared.state.lock().expect("kb state lock");
        let Some(index) = state
            .manifest
            .documents
            .iter()
            .position(|document| document.id == id)
        else {
            return Err(KbError::new(
                "NOT_FOUND",
                format!("document {id} not found"),
            ));
        };
        let dir = self.shared.root.join("docs").join(id);
        if let Err(error) = std::fs::remove_dir_all(&dir) {
            if error.kind() != std::io::ErrorKind::NotFound {
                return Err(KbError::new(
                    "KB_WRITE_FAILED",
                    format!("cannot remove document files: {error}"),
                ));
            }
        }
        state
            .conn
            .execute("DELETE FROM docs_fts WHERE doc_id = ?1", params![id])
            .map_err(|error| KbError::new("KB_WRITE_FAILED", error.to_string()))?;
        let removed = state.manifest.documents.remove(index);
        if let Err(error) = write_json(&self.shared.root.join("manifest.json"), &state.manifest) {
            state.manifest.documents.insert(index, removed);
            return Err(error);
        }
        if let Some(managed) = &removed.managed_path {
            let path = self.shared.root.join(managed);
            let _ = std::fs::remove_file(&path);
            if let Some(parent) = path.parent() {
                let _ = std::fs::remove_dir(parent);
            }
        }
        Ok(json!({
            "success": true,
            "id": id,
            "deleted": true,
        }))
    }

    /// Preview which metadata values a schema replacement would prune.
    pub fn preview_schema_change(&self, fields: Value) -> Result<Value, KbError> {
        let schema = parse_metadata_schema(&fields)?;
        let state = self.shared.state.lock().expect("kb state lock");
        let mut pruning = Vec::new();
        for document in &state.manifest.documents {
            for (key, value) in &document.metadata {
                if !schema_accepts(&schema, key, value) {
                    pruning.push(json!({
                        "id": document.id,
                        "name": document.name,
                        "field": key,
                        "value": value,
                    }));
                }
            }
        }
        Ok(json!({
            "success": true,
            "prunedCount": pruning.len(),
            "pruned": pruning,
        }))
    }

    /// Delete documents by name. Legacy calls without a collection still
    /// work; when the same name exists in more than one collection the result
    /// is marked ambiguous instead of guessing and deleting the wrong record.
    pub fn remove_documents(&self, doc_names: &[String]) -> Result<Value, KbError> {
        self.remove_documents_scoped(doc_names, None)
    }

    pub fn remove_documents_in(
        &self,
        doc_names: &[String],
        collection_id: Option<&str>,
    ) -> Result<Value, KbError> {
        self.remove_documents_scoped(doc_names, collection_id)
    }

    fn remove_documents_scoped(
        &self,
        doc_names: &[String],
        collection_id: Option<&str>,
    ) -> Result<Value, KbError> {
        if doc_names.is_empty() {
            return Err(KbError::invalid("doc_names must be a non-empty array"));
        }
        let mut state = self.shared.state.lock().expect("kb state lock");
        let scoped = match collection_id {
            Some(id) => Some(Self::resolve_collection_id(&state, Some(id))?),
            None => None,
        };
        let mut results = Vec::new();
        let mut removed_ids = Vec::new();
        for name in doc_names {
            let candidates: Vec<&DocumentRecord> = state
                .manifest
                .documents
                .iter()
                .filter(|document| {
                    document.name == *name
                        && scoped
                            .as_deref()
                            .is_none_or(|id| document.collection_id == id)
                })
                .collect();
            if candidates.is_empty() {
                results.push(json!({ "doc_name": name, "status": "not_found" }));
                continue;
            }
            let distinct_collections: HashSet<&str> = candidates
                .iter()
                .map(|document| document.collection_id.as_str())
                .collect();
            if distinct_collections.len() > 1 {
                results.push(json!({
                    "doc_name": name,
                    "status": "ambiguous",
                    "error": "the same name exists in multiple collections; pass collectionId",
                    "collections": distinct_collections.into_iter().collect::<Vec<_>>(),
                }));
                continue;
            }
            let id = candidates
                .iter()
                .max_by(|left, right| left.created_at.cmp(&right.created_at))
                .map(|document| document.id.clone())
                .expect("non-empty candidates");
            let dir = self.shared.root.join("docs").join(&id);
            if let Err(error) = std::fs::remove_dir_all(&dir) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    results.push(json!({
                        "doc_name": name,
                        "status": "failed",
                        "error": error.to_string(),
                    }));
                    continue;
                }
            }
            let _ = state
                .conn
                .execute("DELETE FROM docs_fts WHERE doc_id = ?1", params![id]);
            if let Some(document) = state
                .manifest
                .documents
                .iter()
                .find(|document| document.id == id)
                .cloned()
            {
                if let Some(managed) = &document.managed_path {
                    let path = self.shared.root.join(managed);
                    let _ = std::fs::remove_file(&path);
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::remove_dir(parent);
                    }
                }
            }
            removed_ids.push(id);
            results.push(json!({ "doc_name": name, "status": "deleted" }));
        }
        if !removed_ids.is_empty() {
            state
                .manifest
                .documents
                .retain(|document| !removed_ids.contains(&document.id));
            write_json(&self.shared.root.join("manifest.json"), &state.manifest)?;
        }
        let deleted = results
            .iter()
            .filter(|result| result["status"] == "deleted")
            .count();
        Ok(json!({
            "success": true,
            "results": results,
            "next_steps": next_steps(
                format!("Deleted {deleted} of {} document(s)", doc_names.len()),
                vec!["Use browse_documents to review the remaining library"],
            )
        }))
    }

    // -------------------------------------------------------------------- LLM

    async fn describe_document(
        &self,
        name: &str,
        pages: &[Page],
        cancel: Option<CancellationToken>,
    ) -> String {
        let mut sample = String::new();
        for page in pages.iter().take(3) {
            if sample.chars().count() >= SUMMARY_INPUT_CHARS {
                break;
            }
            sample.push_str(&page.text);
            sample.push('\n');
        }
        let sample: String = sample.chars().take(SUMMARY_INPUT_CHARS).collect();
        if sample.trim().is_empty() {
            return fallback_description(pages);
        }
        let prompt = format!(
            "Write one short description (about 80 characters) of this document for a library \
             listing. Use the document's own language. Output only the description.\n\n\
             Document name: {name}\nBeginning:\n{sample}"
        );
        match self.summarize(&prompt, cancel).await {
            Ok(text) if !text.trim().is_empty() => text,
            _ => fallback_description(pages),
        }
    }

    async fn summarize_nodes(
        &self,
        tasks: Vec<(String, String, String)>,
        cancel: Option<CancellationToken>,
    ) -> Result<HashMap<String, String>, KbError> {
        let mut summaries = HashMap::new();
        let mut tasks = tasks.into_iter();
        let mut pending = FuturesUnordered::new();
        let mut cancelled = false;
        loop {
            while pending.len() < SUMMARY_CONCURRENCY {
                let Some((node_id, title, text)) = tasks.next() else {
                    break;
                };
                let cancel = cancel.clone();
                pending.push(async move {
                    let prompt = format!(
                        "Summarize this document section in about 80 characters, in the section's \
                         own language. Output only the summary.\n\nSection title: {title}\nContent:\n{text}"
                    );
                    let result = self.summarize(&prompt, cancel).await;
                    (node_id, result)
                });
            }
            if pending.is_empty() {
                break;
            }
            let Some((node_id, result)) = pending.next().await else {
                break;
            };
            match result {
                Ok(summary) if !summary.is_empty() => {
                    summaries.insert(node_id, summary);
                }
                Ok(_) => {}
                Err(error) if error.code == "CANCELLED" => {
                    cancelled = true;
                    break;
                }
                Err(error) => {
                    warn!(node = %node_id, error = %error, "knowledge-base summary failed");
                }
            }
        }
        if cancelled {
            return Err(KbError::new("CANCELLED", "indexing was cancelled"));
        }
        Ok(summaries)
    }

    async fn summarize(
        &self,
        prompt: &str,
        cancel: Option<CancellationToken>,
    ) -> Result<String, KbError> {
        let (llm, route, profile) = {
            let deps = self
                .deps
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (deps.llm.clone(), deps.route.clone(), deps.profile.clone())
        };
        let mut options = GenerateOptions::new(route.id.clone(), profile.id.clone());
        options.messages = vec![Message::user(prompt)];
        options.max_tokens = Some(400);
        options.temperature = Some(0.2);
        options.cancel = cancel.clone();
        options.purpose = Some("knowledge-base-summary".into());
        let mut stream = llm
            .stream(&route, &profile, options)
            .await
            .map_err(|error| KbError::new("SUMMARY_FAILED", error.to_string()))?;
        let mut text = String::new();
        while let Some(item) = stream.next().await {
            match item {
                Ok(StreamChunk::TextDelta { text: delta, .. }) => text.push_str(&delta),
                Ok(StreamChunk::Finish { reason, .. }) => {
                    if let FinishReason::Error { failure } | FinishReason::Aborted { failure } =
                        reason
                    {
                        if cancel.as_ref().is_some_and(CancellationToken::is_cancelled) {
                            return Err(KbError::new("CANCELLED", "indexing was cancelled"));
                        }
                        return Err(KbError::new("SUMMARY_FAILED", failure.message));
                    }
                    break;
                }
                Ok(_) => {}
                Err(error) => {
                    if cancel.as_ref().is_some_and(CancellationToken::is_cancelled) {
                        return Err(KbError::new("CANCELLED", "indexing was cancelled"));
                    }
                    return Err(KbError::new("SUMMARY_FAILED", error.to_string()));
                }
            }
        }
        Ok(clean_summary(&text))
    }

    fn document_path(&self, id: &str, name: &str) -> PathBuf {
        self.shared.root.join("docs").join(id).join(name)
    }
}

#[async_trait]
impl KbBackend for KbService {
    async fn browse(&self, offset: u64, limit: u64) -> Result<Value, KbError> {
        self.browse_documents(offset, limit)
    }

    async fn browse_in(
        &self,
        collection_id: Option<String>,
        offset: u64,
        limit: u64,
    ) -> Result<Value, KbError> {
        self.browse_documents_scoped(collection_id.as_deref(), offset, limit)
    }

    async fn search(&self, args: Value) -> Result<Value, KbError> {
        KbService::search(self, args)
    }

    async fn metadata_schema(&self) -> Result<Value, KbError> {
        KbService::metadata_schema(self)
    }

    async fn set_metadata_schema(&self, fields: Value) -> Result<Value, KbError> {
        KbService::set_metadata_schema(self, fields)
    }

    async fn get_document(&self, doc_name: &str) -> Result<Value, KbError> {
        KbService::get_document(self, doc_name)
    }

    async fn document_structure(&self, doc_name: &str, part: u64) -> Result<Value, KbError> {
        KbService::document_structure(self, doc_name, part)
    }

    async fn page_content(&self, doc_name: &str, pages: &str) -> Result<Value, KbError> {
        KbService::page_content(self, doc_name, pages)
    }

    async fn index_document(&self, ctx: &ToolContext, args: Value) -> Result<Value, KbError> {
        KbService::index_document(self, ctx, args).await
    }

    async fn remove_documents(&self, doc_names: &[String]) -> Result<Value, KbError> {
        KbService::remove_documents(self, doc_names)
    }

    async fn remove_documents_in(
        &self,
        doc_names: &[String],
        collection_id: Option<String>,
    ) -> Result<Value, KbError> {
        KbService::remove_documents_in(self, doc_names, collection_id.as_deref())
    }
}

// ---------------------------------------------------------------------------
// citation reader

/// One page of an indexed document, for the citation reader. The id comes from
/// a citation entry, not user input, but it is still restricted to the shape
/// generated by `index_document`.
pub fn page_peek(data_dir: &Path, doc_id: &str, page_no: u32) -> Result<Value, KbError> {
    let id = doc_id.trim();
    if id.is_empty()
        || !id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err(KbError::invalid("invalid document id"));
    }
    let dir = data_dir.join("kb").join("docs").join(id);
    let document: DocumentRecord = read_json(&dir.join("doc.json"))?
        .ok_or_else(|| KbError::new("NOT_FOUND", format!("document {id} not found")))?;
    let pages: Vec<Page> = read_json(&dir.join("pages.json"))?.unwrap_or_default();
    let target = pages
        .iter()
        .find(|page| page.page == page_no)
        .ok_or_else(|| KbError::new("NOT_FOUND", format!("page {page_no} not found")))?;
    let tree: Option<TreeNode> = read_json(&dir.join("tree.json"))?;
    let title_path = tree
        .as_ref()
        .map(|tree| title_path_for_page(tree, page_no))
        .unwrap_or_default();
    Ok(json!({
        "filename": document.name,
        "page": target.page,
        "pageCount": pages.len(),
        "titlePath": title_path,
        "text": target.text,
    }))
}

// ---------------------------------------------------------------------------
// document lookup and presentation

fn parse_metadata_schema(fields: &Value) -> Result<MetadataSchema, KbError> {
    let Some(object) = fields.as_object() else {
        return Err(KbError::invalid("fields must be an object"));
    };
    let mut schema = MetadataSchema::default();
    for (name, spec) in object {
        if name.trim().is_empty() {
            return Err(KbError::invalid("metadata field names cannot be empty"));
        }
        let Some(spec) = spec.as_object() else {
            return Err(KbError::invalid(format!(
                "field {name} must be an object with a type"
            )));
        };
        let kind = spec
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| KbError::invalid(format!("field {name} needs a type")))?;
        if !matches!(kind, "string" | "number" | "boolean") {
            return Err(KbError::invalid(format!(
                "field {name} type must be string, number, or boolean"
            )));
        }
        let description = spec
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        schema.fields.insert(
            name.clone(),
            MetadataField {
                kind: kind.to_owned(),
                description,
            },
        );
    }
    Ok(schema)
}

fn completed_document(document: &DocumentRecord) -> Value {
    let mut value = json!({
        "id": document.id,
        "name": document.name,
        "description": if document.description.is_empty() {
            "No description provided".to_owned()
        } else {
            document.description.clone()
        },
        "status": document.status,
        "created_at": document.created_at,
        "page_count": document.page_count,
        "metadata": document.metadata,
        "collectionId": document.collection_id,
        "managed": document.managed_path.is_some(),
    });
    if let Some(source) = &document.source_path {
        if let Some(object) = value.as_object_mut() {
            object.insert("source".into(), json!(source));
        }
    }
    if let Some(artifact) = &document.source_artifact_id {
        if let Some(object) = value.as_object_mut() {
            object.insert("sourceArtifactId".into(), json!(artifact));
        }
    }
    value
}

fn document_listing(document: &DocumentRecord) -> Value {
    let mut value = completed_document(document);
    if document.metadata.is_empty() {
        if let Some(object) = value.as_object_mut() {
            object.remove("metadata");
        }
    }
    value
}

fn find_document<'a>(
    manifest: &'a Manifest,
    doc_name: &str,
) -> Result<&'a DocumentRecord, KbError> {
    manifest
        .documents
        .iter()
        .filter(|document| document.name == doc_name)
        .max_by(|left, right| left.created_at.cmp(&right.created_at))
        .ok_or_else(|| not_found(manifest, doc_name))
}

fn clone_document(manifest: &Manifest, doc_name: &str) -> Result<DocumentRecord, KbError> {
    find_document(manifest, doc_name).cloned()
}

fn find_document_by_id<'a>(
    manifest: &'a Manifest,
    id: &str,
) -> Result<&'a DocumentRecord, KbError> {
    manifest
        .documents
        .iter()
        .find(|document| document.id == id)
        .ok_or_else(|| KbError::new("NOT_FOUND", format!("document {id} not found")))
}

fn clone_document_by_id(manifest: &Manifest, id: &str) -> Result<DocumentRecord, KbError> {
    find_document_by_id(manifest, id).cloned()
}

fn not_found(manifest: &Manifest, doc_name: &str) -> KbError {
    let needle = doc_name.to_lowercase();
    let similar: Vec<&str> = manifest
        .documents
        .iter()
        .map(|document| document.name.as_str())
        .filter(|name| {
            let lower = name.to_lowercase();
            lower.contains(&needle) || needle.contains(&lower)
        })
        .take(3)
        .collect();
    let message = if similar.is_empty() {
        format!("document \"{doc_name}\" not found")
    } else {
        format!(
            "document \"{doc_name}\" not found; did you mean {}?",
            similar
                .iter()
                .map(|name| format!("\"{name}\""))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    KbError::new("NOT_FOUND", message)
}

// ---------------------------------------------------------------------------
// tree building

#[derive(Clone, Debug, Default)]
struct Section {
    level: usize,
    title: String,
    content: String,
    children: Vec<Section>,
    start_index: u32,
    end_index: u32,
}

fn parse_heading(line: &str) -> Option<(usize, String)> {
    let trimmed = line.trim_start();
    let level = trimmed.chars().take_while(|ch| *ch == '#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = trimmed[level..].trim();
    if rest.is_empty() {
        return None;
    }
    Some((level, rest.trim_end_matches('#').trim().to_owned()))
}

fn build_markdown_tree(name: &str, text: &str) -> (Vec<Page>, TreeNode) {
    let mut flat: Vec<Section> = Vec::new();
    let mut current = Section {
        level: 0,
        title: name.to_owned(),
        ..Default::default()
    };
    let mut saw_heading = false;
    for line in text.lines() {
        if let Some((level, title)) = parse_heading(line) {
            saw_heading = true;
            flat.push(current);
            current = Section {
                level,
                title,
                ..Default::default()
            };
        } else {
            if !current.content.is_empty() {
                current.content.push('\n');
            }
            current.content.push_str(line);
        }
    }
    flat.push(current);

    if !saw_heading {
        let pages = chunk_text_pages(text);
        let mut root = TreeNode {
            title: name.to_owned(),
            start_index: 1,
            end_index: pages.len() as u32,
            ..Default::default()
        };
        root.summary = String::new();
        return (pages, root);
    }

    let mut queue: VecDeque<Section> = flat.into();
    let mut root = queue.pop_front().unwrap_or_default();
    root.children = build_child_sections(&mut queue, 0);
    let mut pages = Vec::new();
    let mut next = 1u32;
    assign_markdown_ranges(&mut root, &mut pages, &mut next);
    let mut tree = section_to_tree(&root);
    if tree.nodes.is_empty() && tree.end_index == 0 {
        tree.start_index = 1;
        tree.end_index = pages.len().max(1) as u32;
    }
    (pages, tree)
}

fn build_child_sections(queue: &mut VecDeque<Section>, parent_level: usize) -> Vec<Section> {
    let mut children = Vec::new();
    while let Some(next) = queue.front() {
        if next.level <= parent_level {
            break;
        }
        let mut section = queue.pop_front().expect("front");
        section.children = build_child_sections(queue, section.level);
        children.push(section);
    }
    children
}

fn assign_markdown_ranges(section: &mut Section, pages: &mut Vec<Page>, next: &mut u32) {
    let content = section.content.trim();
    let mut own = None;
    if !content.is_empty() {
        let page = *next;
        *next += 1;
        pages.push(Page {
            page,
            text: content.to_owned(),
        });
        own = Some(page);
    }
    for child in &mut section.children {
        assign_markdown_ranges(child, pages, next);
    }
    let child_start = section
        .children
        .iter()
        .map(|child| child.start_index)
        .min()
        .filter(|start| *start > 0);
    let child_end = section.children.iter().map(|child| child.end_index).max();
    if own.is_none() && section.children.is_empty() {
        // An empty leaf still needs a readable page so page numbers stay
        // contiguous.
        let page = *next;
        *next += 1;
        pages.push(Page {
            page,
            text: section.title.clone(),
        });
        own = Some(page);
    }
    section.start_index = own.or(child_start).unwrap_or(1);
    section.end_index = child_end.or(own).unwrap_or(section.start_index);
}

fn section_to_tree(section: &Section) -> TreeNode {
    TreeNode {
        title: section.title.clone(),
        node_id: String::new(),
        start_index: section.start_index,
        end_index: section.end_index,
        summary: String::new(),
        nodes: section.children.iter().map(section_to_tree).collect(),
    }
}

fn chunk_text_pages(text: &str) -> Vec<Page> {
    const TARGET_CHARS: usize = 4_000;
    let mut pages = Vec::new();
    let mut buffer = String::new();
    for line in text.lines() {
        if !buffer.is_empty() && buffer.chars().count() + line.chars().count() > TARGET_CHARS {
            pages.push(Page {
                page: pages.len() as u32 + 1,
                text: std::mem::take(&mut buffer),
            });
        }
        if !buffer.is_empty() {
            buffer.push('\n');
        }
        buffer.push_str(line);
    }
    if !buffer.trim().is_empty() {
        pages.push(Page {
            page: pages.len() as u32 + 1,
            text: buffer,
        });
    }
    if pages.is_empty() {
        pages.push(Page {
            page: 1,
            text: text.to_owned(),
        });
    }
    pages
}

fn build_pdf_tree(name: &str, page_count: u32, outline: &[OutlineNode]) -> TreeNode {
    let mut root = TreeNode {
        title: name.to_owned(),
        start_index: 1,
        end_index: page_count.max(1),
        ..Default::default()
    };
    let mut nodes = outline
        .iter()
        .filter_map(|item| outline_to_node(item, page_count))
        .collect::<Vec<_>>();
    if nodes.is_empty() {
        nodes = chunk_nodes(page_count);
    } else {
        finalize_siblings(&mut nodes, 1, page_count.max(1));
    }
    root.nodes = nodes;
    root
}

fn outline_to_node(item: &OutlineNode, page_count: u32) -> Option<TreeNode> {
    let page = item.page?;
    if page == 0 || page > page_count {
        return None;
    }
    let title = if item.title.trim().is_empty() {
        format!("Section at page {page}")
    } else {
        item.title.trim().to_owned()
    };
    Some(TreeNode {
        title,
        node_id: String::new(),
        start_index: page,
        end_index: page,
        summary: String::new(),
        nodes: item
            .children
            .iter()
            .filter_map(|child| outline_to_node(child, page_count))
            .collect(),
    })
}

fn finalize_siblings(nodes: &mut [TreeNode], parent_start: u32, bound_end: u32) {
    let bound_end = bound_end.max(parent_start);
    for index in 0..nodes.len() {
        nodes[index].start_index = nodes[index].start_index.clamp(parent_start, bound_end);
        let next_start = nodes
            .get(index + 1)
            .map(|next| next.start_index)
            .unwrap_or(bound_end + 1);
        let end_bound = if next_start > nodes[index].start_index {
            next_start - 1
        } else {
            bound_end
        };
        let start = nodes[index].start_index;
        finalize_node(&mut nodes[index], end_bound.max(start));
    }
}

fn finalize_node(node: &mut TreeNode, end_bound: u32) {
    if !node.nodes.is_empty() {
        finalize_siblings(&mut node.nodes, node.start_index, end_bound);
    }
    let child_end = node
        .nodes
        .iter()
        .map(|child| child.end_index)
        .max()
        .unwrap_or(0);
    node.end_index = end_bound.max(child_end).max(node.start_index);
}

fn build_chunk_tree(name: &str, page_count: u32) -> TreeNode {
    TreeNode {
        title: name.to_owned(),
        node_id: String::new(),
        start_index: 1,
        end_index: page_count.max(1),
        summary: String::new(),
        nodes: chunk_nodes(page_count),
    }
}

fn chunk_nodes(page_count: u32) -> Vec<TreeNode> {
    let page_count = page_count.max(1);
    let mut nodes = Vec::new();
    let mut start = 1u32;
    while start <= page_count {
        let end = (start + PAGES_PER_CHUNK - 1).min(page_count);
        let title = if start == end {
            format!("Page {start}")
        } else {
            format!("Pages {start}-{end}")
        };
        nodes.push(TreeNode {
            title,
            node_id: String::new(),
            start_index: start,
            end_index: end,
            summary: String::new(),
            nodes: Vec::new(),
        });
        start = end + 1;
    }
    nodes
}

fn assign_node_ids(node: &mut TreeNode) {
    fn walk(node: &mut TreeNode, counter: &mut u32) {
        *counter += 1;
        node.node_id = format!("{counter:04}");
        for child in &mut node.nodes {
            walk(child, counter);
        }
    }
    let mut counter = 0;
    walk(node, &mut counter);
}

// ---------------------------------------------------------------------------
// summaries and page labels

fn summary_tasks(tree: &TreeNode, pages: &[Page]) -> Vec<(String, String, String)> {
    let mut tasks = Vec::new();
    for child in &tree.nodes {
        collect_summary_tasks(child, pages, &mut tasks);
    }
    tasks
}

fn collect_summary_tasks(
    node: &TreeNode,
    pages: &[Page],
    tasks: &mut Vec<(String, String, String)>,
) {
    let mut text = String::new();
    for page in own_pages(node) {
        if let Some(page) = pages.get(page.saturating_sub(1) as usize) {
            if text.chars().count() >= SUMMARY_INPUT_CHARS {
                break;
            }
            text.push_str(&page.text);
            text.push('\n');
        }
    }
    if text.trim().is_empty() && !node.nodes.is_empty() {
        let titles: Vec<&str> = node
            .nodes
            .iter()
            .map(|child| child.title.as_str())
            .collect();
        text = format!("Subsections: {}", titles.join("; "));
    }
    if !text.trim().is_empty() {
        let text: String = text.chars().take(SUMMARY_INPUT_CHARS).collect();
        tasks.push((node.node_id.clone(), node.title.clone(), text));
    }
    for child in &node.nodes {
        collect_summary_tasks(child, pages, tasks);
    }
}

fn apply_summaries(node: &mut TreeNode, summaries: &HashMap<String, String>) {
    if let Some(summary) = summaries.get(&node.node_id) {
        node.summary = summary.clone();
    }
    for child in &mut node.nodes {
        apply_summaries(child, summaries);
    }
}

/// Pages a node owns directly: its range minus every descendant range.
fn own_pages(node: &TreeNode) -> Vec<u32> {
    let start = node.start_index.max(1);
    let end = node.end_index.max(start);
    let width = (end as u64 - start as u64 + 1) as usize;
    if width > 1_000_000 {
        return Vec::new();
    }
    let mut covered = vec![false; width];
    for child in &node.nodes {
        let child_start = child.start_index.max(start);
        let child_end = child.end_index.min(end);
        if child_start > child_end {
            continue;
        }
        for page in child_start..=child_end {
            covered[(page - start) as usize] = true;
        }
    }
    (start..=end)
        .filter(|page| !covered[(page - start) as usize])
        .collect()
}

/// Breadcrumb for one page: ancestor titles from the root's children down to
/// the deepest section that covers it. The root only carries the document
/// name, so it is omitted when a section matched.
fn title_path_for_page(tree: &TreeNode, page: u32) -> Vec<String> {
    fn walk(node: &TreeNode, page: u32, path: &mut Vec<String>) -> bool {
        if page < node.start_index || page > node.end_index {
            return false;
        }
        path.push(node.title.clone());
        for child in &node.nodes {
            if walk(child, page, path) {
                return true;
            }
        }
        true
    }
    let mut path = Vec::new();
    walk(tree, page, &mut path);
    if path.len() > 1 {
        path.remove(0);
    } else {
        path.clear();
    }
    path
}

fn page_labels(
    tree: &TreeNode,
    document: &DocumentRecord,
    page_count: u32,
) -> Vec<(String, String)> {
    let mut labels: Vec<Option<(String, String)>> = vec![None; page_count as usize];
    fn walk(node: &TreeNode, labels: &mut [Option<(String, String)>]) {
        for page in own_pages(node) {
            if page >= 1 && page <= labels.len() as u32 {
                labels[(page - 1) as usize] = Some((node.title.clone(), node.summary.clone()));
            }
        }
        for child in &node.nodes {
            walk(child, labels);
        }
    }
    walk(tree, &mut labels);
    labels
        .into_iter()
        .map(|label| label.unwrap_or_else(|| (document.name.clone(), document.description.clone())))
        .collect()
}

fn fallback_description(pages: &[Page]) -> String {
    for page in pages {
        for line in page.text.lines() {
            let line = line.trim();
            if !line.is_empty() {
                return line.chars().take(160).collect();
            }
        }
    }
    "No description provided".into()
}

/// Listing description for a pre-summarized archive: the body of its
/// `## Summary` (or legacy `## 摘要`) section, collapsed and truncated.
fn markdown_summary(markdown: &str) -> String {
    let mut lines = Vec::new();
    let mut inside = false;
    for line in markdown.lines() {
        if let Some((level, title)) = parse_heading(line) {
            if inside {
                break;
            }
            if level == 2 && (title == "Summary" || title == "摘要") {
                inside = true;
            }
            continue;
        }
        if inside {
            let line = line.trim();
            if !line.is_empty() {
                lines.push(line);
            }
        }
    }
    if lines.is_empty() {
        for line in markdown.lines() {
            let line = line.trim();
            if !line.is_empty() && parse_heading(line).is_none() {
                lines.push(line);
                break;
            }
        }
    }
    lines
        .join(" ")
        .chars()
        .take(240)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn clean_summary(raw: &str) -> String {
    let line = raw
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let line = line
        .trim_matches('"')
        .trim_matches('“')
        .trim_matches('”')
        .trim_matches('\'')
        .trim();
    line.chars().take(300).collect()
}

// ---------------------------------------------------------------------------
// FTS writes

fn insert_fts(
    conn: &Connection,
    document: &DocumentRecord,
    tree: &TreeNode,
    pages: &[Page],
) -> Result<(), KbError> {
    conn.execute(
        "DELETE FROM docs_fts WHERE doc_id = ?1",
        params![document.id],
    )
    .map_err(|error| KbError::new("KB_WRITE_FAILED", error.to_string()))?;
    let labels = page_labels(tree, document, document.page_count);
    let mut statement = conn
        .prepare(
            "INSERT INTO docs_fts (doc_id, page_no, title, summary, body, display_title, excerpt)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )
        .map_err(|error| KbError::new("KB_WRITE_FAILED", error.to_string()))?;
    for page in pages {
        let (title, summary) = labels
            .get(page.page.saturating_sub(1) as usize)
            .cloned()
            .unwrap_or_else(|| (document.name.clone(), document.description.clone()));
        statement
            .execute(params![
                document.id,
                page.page,
                synonyms::index_text(&title),
                synonyms::index_text(&summary),
                synonyms::index_text(&page.text),
                title,
                page.text,
            ])
            .map_err(|error| KbError::new("KB_WRITE_FAILED", error.to_string()))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// metadata

fn validate_metadata(value: &Value, schema: &MetadataSchema) -> Result<(), KbError> {
    let Some(object) = value.as_object() else {
        return Err(KbError::invalid("metadata must be a flat object"));
    };
    if object.is_empty() {
        return Ok(());
    }
    if schema.fields.is_empty() {
        return Err(KbError::invalid(
            "metadata was provided but no metadata schema is declared; call set_metadata_schema first",
        ));
    }
    for (key, value) in object {
        let Some(field) = schema.fields.get(key) else {
            return Err(KbError::invalid(format!(
                "metadata field \"{key}\" is not in the schema"
            )));
        };
        let matches = match field.kind.as_str() {
            "string" => value.is_string(),
            "number" => value.is_number(),
            "boolean" => value.is_boolean(),
            _ => false,
        };
        if !matches {
            return Err(KbError::invalid(format!(
                "metadata field \"{key}\" must be {}",
                field.kind
            )));
        }
    }
    Ok(())
}

fn schema_accepts(schema: &MetadataSchema, key: &str, value: &Value) -> bool {
    let Some(field) = schema.fields.get(key) else {
        return false;
    };
    match field.kind.as_str() {
        "string" => value.is_string(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        _ => false,
    }
}

fn metadata_object(value: &Value) -> BTreeMap<String, Value> {
    value
        .as_object()
        .map(|object| {
            object
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect()
        })
        .unwrap_or_default()
}

fn matches_filter(filter: &Value, metadata: &BTreeMap<String, Value>) -> Result<bool, KbError> {
    let Some(object) = filter.as_object() else {
        return Err(KbError::invalid("metadata_filter must be an object"));
    };
    if object.is_empty() {
        return Ok(true);
    }
    for (key, condition) in object {
        match key.as_str() {
            "$and" => {
                let Some(items) = condition.as_array() else {
                    return Err(KbError::invalid("$and must be an array"));
                };
                for item in items {
                    if !matches_filter(item, metadata)? {
                        return Ok(false);
                    }
                }
            }
            "$or" => {
                let Some(items) = condition.as_array() else {
                    return Err(KbError::invalid("$or must be an array"));
                };
                let mut any = false;
                for item in items {
                    if matches_filter(item, metadata)? {
                        any = true;
                        break;
                    }
                }
                if !any {
                    return Ok(false);
                }
            }
            field => {
                if !matches_condition(metadata.get(field), condition)? {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

fn matches_condition(actual: Option<&Value>, condition: &Value) -> Result<bool, KbError> {
    let Some(object) = condition.as_object() else {
        return Ok(actual.is_some_and(|actual| equal_values(actual, condition)));
    };
    if object.is_empty() {
        return Ok(actual.is_some_and(|actual| equal_values(actual, condition)));
    }
    let mut operators = 0usize;
    for (key, operand) in object {
        if !key.starts_with('$') {
            continue;
        }
        operators += 1;
        let result = match key.as_str() {
            "$eq" => actual.is_some_and(|actual| equal_values(actual, operand)),
            "$ne" => !actual.is_some_and(|actual| equal_values(actual, operand)),
            "$in" => {
                let Some(items) = operand.as_array() else {
                    return Err(KbError::invalid("$in must be an array"));
                };
                actual.is_some_and(|actual| items.iter().any(|item| equal_values(actual, item)))
            }
            "$gt" => compare(actual, operand, |ordering| ordering.is_gt())?,
            "$gte" => compare(actual, operand, |ordering| ordering.is_ge())?,
            "$lt" => compare(actual, operand, |ordering| ordering.is_lt())?,
            "$lte" => compare(actual, operand, |ordering| ordering.is_le())?,
            other => return Err(KbError::invalid(format!("unknown operator {other}"))),
        };
        if !result {
            return Ok(false);
        }
    }
    if operators == 0 {
        return Ok(actual.is_some_and(|actual| equal_values(actual, condition)));
    }
    Ok(true)
}

fn compare(
    actual: Option<&Value>,
    expected: &Value,
    check: impl Fn(std::cmp::Ordering) -> bool,
) -> Result<bool, KbError> {
    let Some(actual) = actual else {
        return Ok(false);
    };
    let ordering = match (actual, expected) {
        (Value::Number(left), Value::Number(right)) => left
            .as_f64()
            .zip(right.as_f64())
            .and_then(|(left, right)| left.partial_cmp(&right)),
        (Value::String(left), Value::String(right)) => Some(left.cmp(right)),
        _ => None,
    };
    Ok(ordering.is_some_and(check))
}

fn equal_values(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => left
            .as_f64()
            .zip(right.as_f64())
            .is_some_and(|(left, right)| left == right),
        _ => left == right,
    }
}

fn parse_sort(value: Option<&Value>) -> Result<Option<i64>, KbError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let sort = value
        .as_i64()
        .ok_or_else(|| KbError::invalid("sort must be 1 or -1"))?;
    if !matches!(sort, 1 | -1) {
        return Err(KbError::invalid("sort must be 1 or -1"));
    }
    Ok(Some(sort))
}

#[derive(Default)]
struct Aggregates {
    sums: Vec<String>,
    avgs: Vec<String>,
}

fn parse_aggregates(value: Option<&Value>, schema: &MetadataSchema) -> Result<Aggregates, KbError> {
    let mut aggregates = Aggregates::default();
    let Some(value) = value else {
        return Ok(aggregates);
    };
    let specs: Vec<&Value> = match value {
        Value::Array(items) => items.iter().collect(),
        Value::Object(object) => {
            if object.keys().any(|key| key.starts_with('$')) {
                vec![value]
            } else {
                object.values().collect()
            }
        }
        Value::Null => return Ok(aggregates),
        _ => return Err(KbError::invalid("aggregates must be an object or array")),
    };
    for spec in specs {
        let Some(object) = spec.as_object() else {
            return Err(KbError::invalid("each aggregate must be an object"));
        };
        for (operator, operand) in object {
            match operator.as_str() {
                "$count" => {}
                "$sum" | "$avg" => {
                    let field = aggregate_field(operand)?;
                    match schema.fields.get(&field) {
                        Some(field) if field.kind == "number" => {}
                        Some(_) => {
                            return Err(KbError::invalid(format!(
                                "{operator} target \"{field}\" must be a number field"
                            )))
                        }
                        None => {
                            return Err(KbError::invalid(format!(
                                "{operator} target \"{field}\" is not in the metadata schema"
                            )))
                        }
                    }
                    if operator == "$sum" {
                        aggregates.sums.push(field);
                    } else {
                        aggregates.avgs.push(field);
                    }
                }
                other => {
                    return Err(KbError::invalid(format!(
                        "unknown aggregate {other}; use $count, $sum, or $avg"
                    )))
                }
            }
        }
    }
    Ok(aggregates)
}

fn aggregate_field(value: &Value) -> Result<String, KbError> {
    let field = value
        .as_str()
        .map(|field| field.trim().trim_start_matches('$'))
        .filter(|field| !field.is_empty());
    field
        .map(str::to_owned)
        .ok_or_else(|| KbError::invalid("$sum/$avg target must be a field name"))
}

fn group_key(document: &DocumentRecord, field: &str) -> (String, Value) {
    match document.metadata.get(field) {
        Some(Value::String(value)) => (value.clone(), Value::String(value.clone())),
        Some(Value::Number(value)) => (value.to_string(), Value::Number(value.clone())),
        Some(Value::Bool(value)) => (value.to_string(), Value::Bool(*value)),
        Some(other) => (other.to_string(), other.clone()),
        None => ("(missing)".into(), Value::String("(missing)".into())),
    }
}

fn numeric_field(document: &DocumentRecord, field: &str) -> Option<f64> {
    document.metadata.get(field).and_then(Value::as_f64)
}

// ---------------------------------------------------------------------------
// structure / page-spec formatting

fn structure_value(node: &TreeNode) -> Value {
    let mut object = Map::new();
    object.insert("title".into(), Value::String(node.title.clone()));
    object.insert("node_id".into(), Value::String(node.node_id.clone()));
    object.insert("start_index".into(), json!(node.start_index));
    object.insert("end_index".into(), json!(node.end_index));
    if !node.summary.is_empty() {
        object.insert("summary".into(), Value::String(node.summary.clone()));
    }
    if !node.nodes.is_empty() {
        object.insert(
            "nodes".into(),
            Value::Array(node.nodes.iter().map(structure_value).collect()),
        );
    }
    Value::Object(object)
}

fn structure_parts(tree: &TreeNode) -> Vec<Value> {
    let full = structure_value(tree);
    if serialized_size(&full) <= STRUCTURE_BUDGET {
        return vec![full];
    }
    if tree.nodes.is_empty() {
        return vec![full];
    }
    let mut parts = Vec::new();
    let mut group = Vec::new();
    let mut size = 0usize;
    for child in &tree.nodes {
        let value = structure_value(child);
        let child_size = serialized_size(&value) + 2;
        if !group.is_empty() && size + child_size > STRUCTURE_BUDGET {
            parts.push(Value::Array(std::mem::take(&mut group)));
            size = 0;
        }
        group.push(value);
        size += child_size;
    }
    if !group.is_empty() {
        parts.push(Value::Array(group));
    }
    if parts.is_empty() {
        vec![full]
    } else {
        parts
    }
}

fn serialized_size(value: &Value) -> usize {
    serde_json::to_string(value)
        .map(|text| text.chars().count())
        .unwrap_or(0)
}

fn parse_page_spec(spec: &str) -> Result<Vec<u32>, KbError> {
    let mut pages = HashSet::new();
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err(KbError::invalid("invalid page specification"));
        }
        let (start, end) = match part.split_once('-') {
            Some((start, end)) => {
                let start = parse_page_number(start)?;
                let end = parse_page_number(end)?;
                if start > end {
                    return Err(KbError::invalid(format!(
                        "invalid page range \"{part}\": start must be <= end"
                    )));
                }
                (start, end)
            }
            None => {
                let page = parse_page_number(part)?;
                (page, page)
            }
        };
        if (end as u64 - start as u64 + 1) > MAX_REQUESTED_PAGES as u64 {
            return Err(KbError::invalid(format!(
                "page specification spans more than {MAX_REQUESTED_PAGES} pages"
            )));
        }
        pages.extend(start..=end);
        if pages.len() > MAX_REQUESTED_PAGES {
            return Err(KbError::invalid(format!(
                "page specification spans more than {MAX_REQUESTED_PAGES} pages"
            )));
        }
    }
    let mut pages: Vec<u32> = pages.into_iter().collect();
    pages.sort_unstable();
    Ok(pages)
}

fn parse_page_number(value: &str) -> Result<u32, KbError> {
    let value = value.trim();
    if value.is_empty() || !value.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(KbError::invalid("invalid page specification"));
    }
    let page: u32 = value
        .parse()
        .map_err(|_| KbError::invalid("invalid page specification"))?;
    if page == 0 {
        return Err(KbError::invalid("page numbers must be positive integers"));
    }
    Ok(page)
}

fn format_page_spec(pages: &[u32]) -> String {
    if pages.is_empty() {
        return String::new();
    }
    let mut ordered: Vec<u32> = pages.to_vec();
    ordered.sort_unstable();
    ordered.dedup();
    let mut ranges = Vec::new();
    let mut start = ordered[0];
    let mut previous = start;
    for page in ordered.into_iter().skip(1) {
        if page == previous + 1 {
            previous = page;
            continue;
        }
        ranges.push(if start == previous {
            start.to_string()
        } else {
            format!("{start}-{previous}")
        });
        start = page;
        previous = page;
    }
    ranges.push(if start == previous {
        start.to_string()
    } else {
        format!("{start}-{previous}")
    });
    ranges.join(",")
}

fn empty_keyword_result(query: &str) -> Value {
    json!({
        "success": true,
        "mode": "keyword",
        "query": query,
        "documents": [],
        "total": 0,
        "next_offset": Value::Null,
        "has_more": false,
        "next_steps": next_steps(
            "No matching pages",
            vec![
                "Try different keywords or synonyms",
                "Use browse_documents to confirm the document is in the library",
            ],
        )
    })
}

// ---------------------------------------------------------------------------
// helpers

fn clamp_limit(limit: u64) -> usize {
    if limit == 0 {
        DEFAULT_LIMIT
    } else {
        (limit as usize).min(MAX_LIMIT)
    }
}

fn unique_name_in_collection(manifest: &Manifest, requested: &str, collection_id: &str) -> String {
    let exists = |name: &str| {
        manifest
            .documents
            .iter()
            .any(|document| document.collection_id == collection_id && document.name == name)
    };
    if !exists(requested) {
        return requested.to_owned();
    }
    let (stem, extension) = match requested.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (requested, String::new()),
    };
    let mut index = 1u32;
    loop {
        let candidate = format!("{stem}_{index}{extension}");
        if !exists(&candidate) {
            return candidate;
        }
        index += 1;
    }
}

#[allow(dead_code)]
fn unique_name(manifest: &Manifest, requested: &str) -> String {
    let exists = |name: &str| {
        manifest
            .documents
            .iter()
            .any(|document| document.name == name)
    };
    if !exists(requested) {
        return requested.to_owned();
    }
    let (stem, extension) = match requested.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (requested, String::new()),
    };
    let mut index = 1u32;
    loop {
        let candidate = format!("{stem}_{index}{extension}");
        if !exists(&candidate) {
            return candidate;
        }
        index += 1;
    }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, KbError> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(KbError::new(
                "KB_READ_FAILED",
                format!("cannot read {}: {error}", path.display()),
            ))
        }
    };
    serde_json::from_slice(&bytes).map(Some).map_err(|error| {
        KbError::new(
            "KB_READ_FAILED",
            format!("cannot parse {}: {error}", path.display()),
        )
    })
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), KbError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            KbError::new(
                "KB_WRITE_FAILED",
                format!("cannot create {}: {error}", parent.display()),
            )
        })?;
    }
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|error| KbError::new("KB_WRITE_FAILED", error.to_string()))?;
    std::fs::write(path, bytes).map_err(|error| {
        KbError::new(
            "KB_WRITE_FAILED",
            format!("cannot write {}: {error}", path.display()),
        )
    })
}

#[cfg(test)]
pub(crate) mod tests_support {
    use super::*;
    use xgrass_harness::host::RuntimePaths;
    use xgrass_harness::llm::{ContentBlock, LlmAdapter, LlmError, LlmStream};

    pub(crate) struct KbTestSupport {
        data_dir: PathBuf,
    }

    struct FixedLlm;

    #[async_trait]
    impl LlmAdapter for FixedLlm {
        fn api(&self) -> &'static str {
            "fixed-test"
        }

        async fn stream(
            &self,
            _route: &ProviderRoute,
            _profile: &ModelProfile,
            _options: GenerateOptions,
        ) -> Result<LlmStream, LlmError> {
            let chunks = vec![
                StreamChunk::BlockStart {
                    index: 0,
                    block_type: "text".into(),
                },
                StreamChunk::TextDelta {
                    index: 0,
                    text: "Short description".into(),
                },
                StreamChunk::BlockEnd {
                    index: 0,
                    block: ContentBlock::text("done"),
                },
                StreamChunk::Finish {
                    reason: FinishReason::Stop,
                    replay_state: None,
                },
            ];
            Ok(Box::pin(futures::stream::iter(chunks.into_iter().map(Ok))))
        }
    }

    impl KbTestSupport {
        pub(crate) fn new(data_dir: &Path) -> Self {
            Self {
                data_dir: data_dir.to_path_buf(),
            }
        }

        pub(crate) fn markdown_service(&self) -> KbService {
            let mut llm = LlmRuntime::new();
            llm.register(Arc::new(FixedLlm));
            KbService::new(KbConfig {
                data_dir: self.data_dir.clone(),
                runtime: Arc::new(RuntimePaths::default()),
                llm: Arc::new(llm),
                route: ProviderRoute {
                    id: "fixed-test".into(),
                    api: "fixed-test".into(),
                    base_url: "https://fixed.invalid".into(),
                    ..Default::default()
                },
                profile: ModelProfile {
                    id: "fixed-model".into(),
                    ..Default::default()
                },
                extractor: Arc::new(PythonExtractor),
                citations: Arc::new(Mutex::new(CitationCatalog::default())),
            })
            .unwrap()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use futures::stream;
    use std::path::PathBuf;
    use xgrass_harness::host::StdHostFs;
    use xgrass_harness::llm::{ContentBlock, LlmAdapter, LlmError, LlmStream};
    use xgrass_harness::tool::ToolContext;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xgrass-kb-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn context(root: &Path) -> ToolContext {
        ToolContext {
            call_id: "c".into(),
            cwd: root.to_path_buf(),
            host: Arc::new(StdHostFs::new(root)),
            shell: Arc::new(xgrass_harness::host::StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        }
    }

    fn route() -> ProviderRoute {
        ProviderRoute {
            id: "fake".into(),
            api: "fake".into(),
            base_url: "https://fake.invalid".into(),
            ..Default::default()
        }
    }

    fn profile() -> ModelProfile {
        ModelProfile {
            id: "fake-model".into(),
            ..Default::default()
        }
    }

    struct TextAdapter {
        text: String,
    }

    #[async_trait]
    impl LlmAdapter for TextAdapter {
        fn api(&self) -> &'static str {
            "fake"
        }

        async fn stream(
            &self,
            _route: &ProviderRoute,
            _profile: &ModelProfile,
            _options: GenerateOptions,
        ) -> Result<LlmStream, LlmError> {
            let text = self.text.clone();
            let chunks = vec![
                StreamChunk::BlockStart {
                    index: 0,
                    block_type: "text".into(),
                },
                StreamChunk::TextDelta { index: 0, text },
                StreamChunk::BlockEnd {
                    index: 0,
                    block: ContentBlock::text("done"),
                },
                StreamChunk::Finish {
                    reason: FinishReason::Stop,
                    replay_state: None,
                },
            ];
            Ok(Box::pin(stream::iter(chunks.into_iter().map(Ok))))
        }
    }

    fn fake_llm(text: &str) -> Arc<LlmRuntime> {
        let mut runtime = LlmRuntime::new();
        runtime.register(Arc::new(TextAdapter { text: text.into() }));
        Arc::new(runtime)
    }

    struct FixedExtractor {
        pages: Vec<String>,
        outline: Vec<OutlineNode>,
    }

    #[async_trait]
    impl KbExtractor for FixedExtractor {
        async fn extract(
            &self,
            _path: &Path,
            _kind: DocKind,
            _runtime: &RuntimePaths,
        ) -> Result<ExtractedDocument, KbError> {
            Ok(ExtractedDocument {
                pages: self.pages.clone(),
                outline: self.outline.clone(),
                text: None,
            })
        }
    }

    fn service_with(
        data_dir: &Path,
        llm: Arc<LlmRuntime>,
        extractor: Arc<dyn KbExtractor>,
    ) -> KbService {
        KbService::new(KbConfig {
            data_dir: data_dir.to_path_buf(),
            runtime: Arc::new(RuntimePaths::default()),
            llm,
            route: route(),
            profile: profile(),
            extractor,
            citations: Arc::new(Mutex::new(CitationCatalog::default())),
        })
        .unwrap()
    }

    fn markdown_service(data_dir: &Path) -> KbService {
        service_with(data_dir, fake_llm("摘要"), Arc::new(PythonExtractor))
    }

    fn write_file(root: &Path, name: &str, text: &str) {
        std::fs::write(root.join(name), text).unwrap();
    }

    #[tokio::test]
    async fn markdown_heading_tree_has_node_ids_ranges_and_summaries() {
        let root = temp_dir();
        write_file(
            &root,
            "manual.md",
            "# Intro\nintro text\n\n## Details\ndetails text\n\n## More\nmore text\n",
        );
        let kb = markdown_service(&root);
        let outcome = kb
            .index_document(&context(&root), json!({ "path": "manual.md" }))
            .await
            .unwrap();
        assert_eq!(outcome["page_count"], 3);
        assert!(!outcome["description"].as_str().unwrap().is_empty());

        let id = outcome["id"].as_str().unwrap();
        let tree: TreeNode = read_json(&root.join("kb/docs").join(id).join("tree.json"))
            .unwrap()
            .unwrap();
        assert_eq!(tree.node_id, "0001");
        assert_eq!((tree.start_index, tree.end_index), (1, 3));
        let intro = tree
            .nodes
            .iter()
            .find(|node| node.title == "Intro")
            .unwrap();
        assert_eq!(intro.node_id, "0002");
        assert_eq!((intro.start_index, intro.end_index), (1, 3));
        let details = intro
            .nodes
            .iter()
            .find(|node| node.title == "Details")
            .unwrap();
        assert_eq!((details.start_index, details.end_index), (2, 2));
        assert_ne!(intro.node_id, details.node_id);
        assert!(!intro.summary.is_empty());
        assert!(intro.nodes.iter().all(|node| !node.summary.is_empty()));

        let pages: Vec<Page> = read_json(&root.join("kb/docs").join(id).join("pages.json"))
            .unwrap()
            .unwrap();
        assert_eq!(pages[0].text, "intro text");
        assert_eq!(pages[2].text, "more text");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn index_markdown_builds_a_tree_and_declares_archive_metadata() {
        let root = temp_dir();
        let kb = markdown_service(&root);
        let markdown = "# Chat · 2026-12-12\n\n## 元信息\n\n- session_id: s1\n\n## 摘要\n\nhandoff summary\n\n## 对话\n\n### 第 1 轮\n\n#### 用户\n\nhello\n\n#### 助手\n\nanswer\n";
        let outcome = kb
            .index_markdown(
                "compact abc · Chat",
                markdown,
                json!({
                    "source": "compaction",
                    "session_id": "s1",
                    "compaction_id": "abc",
                }),
            )
            .unwrap();
        assert_eq!(outcome["description"], "handoff summary");
        assert_eq!(outcome["metadata"]["source"], "compaction");
        assert_eq!(outcome["name"], "compact abc · Chat");

        let id = outcome["id"].as_str().unwrap();
        let tree: TreeNode = read_json(&root.join("kb/docs").join(id).join("tree.json"))
            .unwrap()
            .unwrap();
        assert_eq!(tree.nodes[0].title, "Chat · 2026-12-12");
        let info = tree.nodes[0]
            .nodes
            .iter()
            .find(|node| node.title == "元信息")
            .unwrap();
        assert_eq!(info.start_index, 1);
        let dialog = tree.nodes[0]
            .nodes
            .iter()
            .find(|node| node.title == "对话")
            .unwrap();
        assert_eq!(dialog.nodes[0].title, "第 1 轮");
        assert_eq!(dialog.nodes[0].nodes[0].title, "用户");

        let schema: MetadataSchema = read_json(&root.join("kb/metadata_schema.json"))
            .unwrap()
            .unwrap();
        assert!(schema.fields.contains_key("source"));
        assert!(schema.fields.contains_key("session_id"));
        assert!(schema.fields.contains_key("compaction_id"));

        // A duplicate name still gets the `_1` suffix.
        let again = kb
            .index_markdown("compact abc · Chat", markdown, json!({}))
            .unwrap();
        assert_eq!(again["name"], "compact abc · Chat_1");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn markdown_summary_supports_english_archive_headings() {
        let markdown = "# Chat · 2026-12-12\n\n## Metadata\n\n- session_id: s1\n\n## Summary\n\nhandoff summary\n\n## Conversation\n\n### Turn 1\n\n#### User\n\nhello\n\n#### Assistant\n\nanswer\n";
        assert_eq!(markdown_summary(markdown), "handoff summary");
        let legacy = "# Chat · 2026-12-12\n\n## 元信息\n\n- session_id: s1\n\n## 摘要\n\n旧摘要\n\n## 对话\n";
        assert_eq!(markdown_summary(legacy), "旧摘要");
    }

    #[tokio::test]
    async fn pdf_outline_and_ten_page_chunks_build_nodes() {
        let root = temp_dir();
        write_file(&root, "book.pdf", "%PDF");
        let pages: Vec<String> = (0..25).map(|index| format!("page {index}")).collect();
        let outline = vec![
            OutlineNode {
                title: "Chapter 1".into(),
                page: Some(1),
                children: vec![OutlineNode {
                    title: "Section 1.1".into(),
                    page: Some(3),
                    children: vec![],
                }],
            },
            OutlineNode {
                title: "Chapter 2".into(),
                page: Some(10),
                children: vec![],
            },
        ];
        let kb = service_with(
            &root,
            fake_llm("摘要"),
            Arc::new(FixedExtractor {
                pages,
                outline: outline.clone(),
            }),
        );
        let outcome = kb
            .index_document(&context(&root), json!({ "path": "book.pdf" }))
            .await
            .unwrap();
        let id = outcome["id"].as_str().unwrap();
        let tree: TreeNode = read_json(&root.join("kb/docs").join(id).join("tree.json"))
            .unwrap()
            .unwrap();
        assert_eq!(tree.nodes.len(), 2);
        assert_eq!((tree.nodes[0].start_index, tree.nodes[0].end_index), (1, 9));
        assert_eq!(tree.nodes[0].nodes[0].start_index, 3);
        assert_eq!(tree.nodes[1].start_index, 10);
        assert_eq!(tree.nodes[1].end_index, 25);

        // Without an outline the root gets ten-page chunks.
        let kb = service_with(
            &root,
            fake_llm("摘要"),
            Arc::new(FixedExtractor {
                pages: (0..25).map(|index| format!("page {index}")).collect(),
                outline: vec![],
            }),
        );
        let outcome = kb
            .index_document(
                &context(&root),
                json!({ "path": "book.pdf", "name": "chunked.pdf" }),
            )
            .await
            .unwrap();
        let id = outcome["id"].as_str().unwrap();
        let tree: TreeNode = read_json(&root.join("kb/docs").join(id).join("tree.json"))
            .unwrap()
            .unwrap();
        assert_eq!(tree.nodes.len(), 3);
        assert_eq!(tree.nodes[0].title, "Pages 1-10");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn browse_pages_newest_first_and_suffixes_duplicate_names() {
        let root = temp_dir();
        write_file(&root, "notes.md", "# A\none\n");
        let kb = markdown_service(&root);
        kb.index_document(&context(&root), json!({ "path": "notes.md" }))
            .await
            .unwrap();
        kb.index_document(&context(&root), json!({ "path": "notes.md" }))
            .await
            .unwrap();

        let listing = kb.browse_documents(0, 1).unwrap();
        assert_eq!(listing["total"], 2);
        assert_eq!(listing["has_more"], true);
        assert_eq!(listing["next_offset"], 1);
        let all = kb.browse_documents(0, 10).unwrap();
        let names: Vec<&str> = all["documents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|document| document["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"notes.md") && names.contains(&"notes_1.md"));

        // Same-name records resolve to the newest one.
        {
            let mut state = kb.shared.state.lock().unwrap();
            state.manifest.documents.push(DocumentRecord {
                id: "kb-old".into(),
                name: "legacy.md".into(),
                description: "old".into(),
                status: "completed".into(),
                created_at: "2020-01-01T00:00:00.000Z".into(),
                page_count: 1,
                metadata: BTreeMap::new(),
                source_path: None,
                collection_id: DEFAULT_COLLECTION_ID.into(),
                managed_path: None,
                source_artifact_id: None,
            });
            state.manifest.documents.push(DocumentRecord {
                id: "kb-new".into(),
                name: "legacy.md".into(),
                description: "new".into(),
                status: "completed".into(),
                created_at: "2024-01-01T00:00:00.000Z".into(),
                page_count: 2,
                metadata: BTreeMap::new(),
                source_path: None,
                collection_id: DEFAULT_COLLECTION_ID.into(),
                managed_path: None,
                source_artifact_id: None,
            });
        }
        let document = kb.get_document("legacy.md").unwrap();
        assert_eq!(document["description"], "new");
        assert_eq!(document["page_count"], 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn page_spec_parses_and_reports_out_of_range_pages() {
        let root = temp_dir();
        write_file(
            &root,
            "pages.md",
            "# One\nfirst\n\n# Two\nsecond\n\n# Three\nthird\n",
        );
        let kb = markdown_service(&root);
        let outcome = kb
            .index_document(&context(&root), json!({ "path": "pages.md" }))
            .await
            .unwrap();
        let doc_id = outcome["id"].as_str().unwrap();
        let content = kb.page_content("pages.md", "1-2").unwrap();
        assert_eq!(content["content"].as_array().unwrap().len(), 2);
        assert_eq!(content["returned_pages"], "1-2");
        assert_eq!(content["content"][0]["index"], 1);
        assert_eq!(content["citations"][0]["kind"], "kb");
        assert_eq!(content["citations"][0]["docId"], doc_id);
        assert_eq!(content["citations"][0]["pageNo"], 1);
        let peek = page_peek(&root, doc_id, 1).unwrap();
        assert_eq!(peek["filename"], "pages.md");
        assert_eq!(peek["page"], 1);
        assert!(peek["text"].as_str().unwrap().contains("first"));
        assert_eq!(peek["titlePath"], json!(["One"]));
        assert_eq!(page_peek(&root, doc_id, 99).unwrap_err().code, "NOT_FOUND");
        assert_eq!(
            page_peek(&root, "../kb", 1).unwrap_err().code,
            "INVALID_INPUT"
        );
        // Reading the same page again reuses its number.
        let again = kb.page_content("pages.md", "1").unwrap();
        assert_eq!(again["content"][0]["index"], 1);
        let content = kb.page_content("pages.md", "3,99").unwrap();
        assert_eq!(content["content"].as_array().unwrap().len(), 1);
        assert!(content["next_steps"]["options"][0]
            .as_str()
            .unwrap()
            .contains("document has 3 pages"));
        assert_eq!(
            kb.page_content("pages.md", "99").unwrap_err().code,
            "INVALID_INPUT"
        );
        assert_eq!(parse_page_spec("0").unwrap_err().code, "INVALID_INPUT");
        assert_eq!(parse_page_spec("a-b").unwrap_err().code, "INVALID_INPUT");
        assert_eq!(parse_page_spec("5-3").unwrap_err().code, "INVALID_INPUT");
        assert_eq!(format_page_spec(&[1, 2, 3, 5]), "1-3,5");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn oversized_pages_are_truncated_with_a_continuation_hint() {
        let root = temp_dir();
        let huge = "x".repeat(100_000);
        write_file(
            &root,
            "big.md",
            &format!("# One\n{huge}\n\n# Two\nsmall section\n"),
        );
        let kb = markdown_service(&root);
        kb.index_document(&context(&root), json!({ "path": "big.md" }))
            .await
            .unwrap();
        let content = kb.page_content("big.md", "1-2").unwrap();
        assert_eq!(content["content"].as_array().unwrap().len(), 1);
        assert_eq!(content["returned_pages"], "1");
        assert!(content["next_steps"]["options"][0]
            .as_str()
            .unwrap()
            .contains('2'));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn invalid_path_and_empty_document_return_errors() {
        let root = temp_dir();
        let kb = service_with(
            &root,
            fake_llm("摘要"),
            Arc::new(FixedExtractor {
                pages: vec!["   ".into()],
                outline: vec![],
            }),
        );
        let missing = kb
            .index_document(&context(&root), json!({ "path": "missing.pdf" }))
            .await
            .unwrap_err();
        assert_eq!(missing.code, "DOCUMENT_NOT_FOUND");
        write_file(&root, "empty.pdf", "%PDF");
        let empty = kb
            .index_document(&context(&root), json!({ "path": "empty.pdf" }))
            .await
            .unwrap_err();
        assert_eq!(empty.code, "INVALID_INPUT");
        let unsupported = kb
            .index_document(&context(&root), json!({ "path": "empty.xlsx" }))
            .await
            .unwrap_err();
        assert_eq!(unsupported.code, "INVALID_INPUT");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn summary_failure_still_completes_indexing() {
        let root = temp_dir();
        write_file(&root, "doc.md", "# Heading\nsome text\n");
        let kb = service_with(
            &root,
            Arc::new(LlmRuntime::new()),
            Arc::new(PythonExtractor),
        );
        let outcome = kb
            .index_document(&context(&root), json!({ "path": "doc.md" }))
            .await
            .unwrap();
        assert_eq!(outcome["status"], "completed");
        let id = outcome["id"].as_str().unwrap();
        let tree: TreeNode = read_json(&root.join("kb/docs").join(id).join("tree.json"))
            .unwrap()
            .unwrap();
        assert_eq!(tree.nodes[0].summary, "");
        assert_eq!(outcome["description"], "some text");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn keyword_search_uses_hownet_synonyms() {
        let root = temp_dir();
        std::fs::create_dir_all(root.join("kb")).unwrap();
        std::fs::write(
            root.join("kb/hownet.txt"),
            "NO.=1\nW_C=维修\nW_E=repair\nDEF={repair|修理}\n\n\
             NO.=2\nW_C=修理\nW_E=fix\nDEF={repair|修理}\n\n\
             NO.=3\nW_C=检修\nW_E=mending\nDEF={repair|修理}\n",
        )
        .unwrap();
        write_file(&root, "repair.md", "# 设备维修\n本手册说明设备维修步骤。\n");
        let kb = markdown_service(&root);
        kb.index_document(&context(&root), json!({ "path": "repair.md" }))
            .await
            .unwrap();
        let result = kb.search(json!({ "query": "修理" })).unwrap();
        assert_eq!(result["total"], 1, "{result}");
        let document = &result["documents"][0];
        assert_eq!(document["name"], "repair.md");
        assert!(!document["matches"].as_array().unwrap().is_empty());
        assert_eq!(document["matches"][0]["index"], 1);
        assert_eq!(result["citations"][0]["kind"], "kb");
        assert_eq!(result["citations"][0]["filename"], "repair.md");
        let snippet = document["matches"][0]["snippet"].as_str().unwrap();
        assert!(snippet.contains("维修"), "{snippet}");

        let miss = kb.search(json!({ "query": "不存在的词" })).unwrap();
        assert_eq!(miss["total"], 0);
        assert!(miss["next_steps"]["options"][0]
            .as_str()
            .unwrap()
            .contains("synonyms"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn keyword_search_uses_embedded_synonyms_without_external_files() {
        let root = temp_dir();
        write_file(
            &root,
            "manual.md",
            "# 设备保养\n请按手册说明定期保养设备，检查毛病。\n",
        );
        write_file(&root, "happy.md", "# Glad\nEverything looks glad today.\n");
        write_file(
            &root,
            "car.md",
            "# Motorcar\nA motorcar is parked outside.\n",
        );
        write_file(&root, "error.md", "# Blunder\nThat blunder cost time.\n");
        let kb = markdown_service(&root);
        for name in ["manual.md", "happy.md", "car.md", "error.md"] {
            kb.index_document(&context(&root), json!({ "path": name }))
                .await
                .unwrap();
        }
        let shared = kb.shared();
        assert!(!root.join("kb/hownet.txt").exists());
        assert!(!root.join("kb/wordnet").exists());
        assert!(!root.join("kb/data.noun").exists());

        for (query, expected_doc) in [
            ("维修", "manual.md"),
            ("故障", "manual.md"),
            ("happy", "happy.md"),
            ("automobile", "car.md"),
            ("error", "error.md"),
        ] {
            let empty_expression = synonyms::match_query(query, &Lexicon::empty()).unwrap();
            assert!(!empty_expression.contains(" OR "), "{empty_expression}");
            let empty_hits: i64 = {
                let state = shared.state.lock().unwrap();
                state
                    .conn
                    .query_row(
                        "SELECT COUNT(*) FROM docs_fts WHERE docs_fts MATCH ?1",
                        params![empty_expression],
                        |row| row.get(0),
                    )
                    .unwrap()
            };
            assert_eq!(
                empty_hits, 0,
                "empty lexicon unexpectedly matched {query} via {empty_expression}"
            );
            let result = kb.search(json!({ "query": query })).unwrap();
            assert!(result["total"].as_u64().unwrap() >= 1, "{query}: {result}");
            let documents = result["documents"].as_array().unwrap();
            assert!(
                documents
                    .iter()
                    .any(|document| document["name"] == expected_doc),
                "{query}: {result}"
            );
        }

        let zh_only = kb.search(json!({ "query": "故障" })).unwrap();
        assert!(zh_only["documents"]
            .as_array()
            .unwrap()
            .iter()
            .all(|document| document["name"] == "manual.md"));
        let en_only = kb.search(json!({ "query": "error" })).unwrap();
        assert!(en_only["documents"]
            .as_array()
            .unwrap()
            .iter()
            .all(|document| document["name"] == "error.md"));

        let expression = synonyms::match_query("零件号AB-12", &shared.lexicon).unwrap();
        assert_eq!(expression, "\"零件\" AND \"件号\" AND \"ab\" AND \"12\"");

        let first = kb.search(json!({ "query": "happy" })).unwrap();
        let second = kb.search(json!({ "query": "happy" })).unwrap();
        assert_eq!(first["total"], second["total"]);
        assert_eq!(first["documents"], second["documents"]);

        let reopened = KbShared::open(&root).unwrap();
        assert!(Arc::ptr_eq(&shared.lexicon, &reopened.lexicon));
        assert!(!root.join("kb/hownet.txt").exists());
        assert!(!root.join("kb/wordnet").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn metadata_filters_and_group_aggregates() {
        let root = temp_dir();
        write_file(&root, "a.md", "# A\nAcme 10-K 2022\n");
        write_file(&root, "b.md", "# B\nBeta 10-K 2021\n");
        write_file(&root, "c.md", "# C\nAcme 8-K 2023\n");
        let kb = markdown_service(&root);
        kb.set_metadata_schema(json!({
            "company": { "type": "string", "description": "Issuer" },
            "form_type": { "type": "string", "description": "Filing type" },
            "fiscal_year": { "type": "number", "description": "Year" },
            "pageNum": { "type": "number", "description": "Pages" }
        }))
        .unwrap();
        for (path, company, form, year, pages) in [
            ("a.md", "Acme", "10-K", 2022, 10),
            ("b.md", "Beta", "10-K", 2021, 20),
            ("c.md", "Acme", "8-K", 2023, 5),
        ] {
            kb.index_document(
                &context(&root),
                json!({
                    "path": path,
                    "metadata": {
                        "company": company,
                        "form_type": form,
                        "fiscal_year": year,
                        "pageNum": pages
                    }
                }),
            )
            .await
            .unwrap();
        }
        let filtered = kb
            .search(json!({
                "mode": "metadata",
                "metadata_filter": {
                    "fiscal_year": { "$gte": 2022 },
                    "company": { "$in": ["Acme", "Beta"] }
                }
            }))
            .unwrap();
        assert_eq!(filtered["total"], 2, "{filtered}");

        let grouped = kb
            .search(json!({
                "mode": "metadata",
                "group_by": ["company", "form_type"],
                "aggregates": {
                    "total_pages": { "$sum": "$pageNum" },
                    "avg_year": { "$avg": "$fiscal_year" }
                },
                "sort": 1
            }))
            .unwrap();
        assert_eq!(grouped["total_groups"], 3, "{grouped}");
        let groups = grouped["groups"].as_array().unwrap();
        assert_eq!(groups[0]["keys"]["company"], "Acme");
        assert_eq!(groups[0]["count"], 1);
        assert_eq!(groups[0]["sums"]["pageNum"], 10.0);
        assert_eq!(groups[0]["avgs"]["fiscal_year"], 2022.0);

        let bad_sum = kb
            .search(json!({
                "mode": "metadata",
                "group_by": ["company"],
                "aggregates": { "bad": { "$sum": "$company" } }
            }))
            .unwrap_err();
        assert_eq!(bad_sum.code, "INVALID_INPUT");

        // Array form from the PageIndex cookbook is accepted too.
        let array_grouped = kb
            .search(json!({
                "mode": "metadata",
                "group_by": ["company"],
                "aggregates": [{ "$count": {} }, { "$sum": "$pageNum" }]
            }))
            .unwrap();
        let acme = array_grouped["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|group| group["keys"]["company"] == "Acme")
            .unwrap();
        assert_eq!(acme["count"], 2);
        assert_eq!(acme["sums"]["pageNum"], 15.0);

        // Missing fields fall into (missing).
        write_file(&root, "d.md", "# D\nno metadata\n");
        kb.index_document(&context(&root), json!({ "path": "d.md" }))
            .await
            .unwrap();
        let grouped = kb
            .search(json!({
                "mode": "metadata",
                "group_by": ["company"]
            }))
            .unwrap();
        assert!(grouped["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|group| group["keys"]["company"] == "(missing)"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn metadata_requires_a_schema_and_schema_changes_prune_values() {
        let root = temp_dir();
        write_file(&root, "a.md", "# A\nAcme 2022\n");
        let kb = markdown_service(&root);
        let error = kb
            .index_document(
                &context(&root),
                json!({ "path": "a.md", "metadata": { "company": "Acme" } }),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code, "INVALID_INPUT");

        kb.set_metadata_schema(json!({
            "company": { "type": "string" },
            "fiscal_year": { "type": "number" }
        }))
        .unwrap();
        kb.index_document(
            &context(&root),
            json!({ "path": "a.md", "metadata": { "company": "Acme", "fiscal_year": 2022 } }),
        )
        .await
        .unwrap();
        kb.set_metadata_schema(json!({
            "company": { "type": "string" }
        }))
        .unwrap();
        let document = kb.get_document("a.md").unwrap();
        assert_eq!(document["metadata"]["company"], "Acme");
        assert!(document["metadata"].get("fiscal_year").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn remove_document_deletes_files_and_search_rows() {
        let root = temp_dir();
        write_file(&root, "gone.md", "# Gone\nkeyword\n");
        let kb = markdown_service(&root);
        kb.index_document(&context(&root), json!({ "path": "gone.md" }))
            .await
            .unwrap();
        let removed = kb.remove_documents(&["gone.md".to_string()]).unwrap();
        assert_eq!(removed["results"][0]["status"], "deleted");
        assert!(
            kb.search(json!({ "query": "keyword" })).unwrap()["total"]
                .as_u64()
                .unwrap()
                == 0
        );
        assert_eq!(kb.get_document("gone.md").unwrap_err().code, "NOT_FOUND");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn reindex_failure_keeps_old_data_and_delete_wins_over_late_write() {
        let root = temp_dir();
        write_file(&root, "a.md", "# A\n\nalpha content\n");
        let kb = markdown_service(&root);
        let ctx = context(&root);
        let created = kb
            .index_document(&ctx, json!({ "path": "a.md" }))
            .await
            .unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        let before = kb.page_content_by_id(&id, "1").unwrap();
        let before_text = before["content"][0]["text"].as_str().unwrap().to_string();
        assert!(before_text.contains("alpha content"));

        // Extraction failure during reindex leaves the old document intact.
        let failed = kb
            .index_file(IndexFileRequest {
                absolute_path: root.join("missing.md"),
                requested_name: None,
                metadata: json!({}),
                cancel: None,
                existing_id: Some(id.clone()),
                source_path: None,
                collection_id: None,
                managed_path: None,
                source_artifact_id: None,
            })
            .await
            .unwrap_err();
        assert_eq!(failed.code, "DOCUMENT_READ_FAILED");
        let after_failure = kb.page_content_by_id(&id, "1").unwrap();
        assert_eq!(after_failure["content"][0]["text"], before_text);
        assert_eq!(kb.document_by_id(&id).unwrap()["id"], id);

        // A delete that lands during/after extraction cannot be resurrected by
        // a late reindex commit for the deleted id.
        write_file(&root, "b.md", "# B\n\nbeta content\n");
        kb.delete_document_by_id(&id).unwrap();
        let late = kb
            .index_file(IndexFileRequest {
                absolute_path: root.join("b.md"),
                requested_name: None,
                metadata: json!({}),
                cancel: None,
                existing_id: Some(id.clone()),
                source_path: None,
                collection_id: None,
                managed_path: None,
                source_artifact_id: None,
            })
            .await
            .unwrap_err();
        assert_eq!(late.code, "NOT_FOUND");
        assert!(kb.document_by_id(&id).is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn migrate_legacy_kb_dir_copies_once_and_never_overwrites() {
        let root = temp_dir();
        let src = root.join("kb");
        let dest = root.join("apps/knowledge/data/kb");
        std::fs::create_dir_all(src.join("docs")).unwrap();
        std::fs::write(src.join("manifest.json"), "{\"documents\":[]}").unwrap();
        crate::kb::migrate_legacy_kb_dir(&src, &dest).unwrap();
        assert!(dest.join(".migrated").is_file());
        assert_eq!(
            std::fs::read_to_string(dest.join("manifest.json")).unwrap(),
            "{\"documents\":[]}"
        );
        std::fs::write(src.join("manifest.json"), "{\"documents\":[1]}").unwrap();
        crate::kb::migrate_legacy_kb_dir(&src, &dest).unwrap();
        assert_eq!(
            std::fs::read_to_string(dest.join("manifest.json")).unwrap(),
            "{\"documents\":[]}"
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
