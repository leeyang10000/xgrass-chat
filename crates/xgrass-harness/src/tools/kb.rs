//! PageIndex-style knowledge-base tools.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::llm::ToolSchema;
use crate::tool::{Tool, ToolContext, ToolOutcome, ToolPipeline};

/// Structured backend failure with a stable machine code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KbError {
    pub code: String,
    pub message: String,
}

impl KbError {
    /// Build a failure.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    /// A caller mistake.
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("INVALID_INPUT", message)
    }
}

impl std::fmt::Display for KbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for KbError {}

/// Storage, search, and ingestion behind the knowledge-base tools.
#[async_trait]
pub trait KbBackend: Send + Sync {
    /// Newest-first document listing.
    async fn browse(&self, offset: u64, limit: u64) -> Result<Value, KbError>;
    /// Collection-scoped listing; default ignores the scope for old backends.
    async fn browse_in(
        &self,
        collection_id: Option<String>,
        offset: u64,
        limit: u64,
    ) -> Result<Value, KbError> {
        let _ = collection_id;
        self.browse(offset, limit).await
    }
    /// Keyword FTS or metadata filtering/aggregation.
    async fn search(&self, args: Value) -> Result<Value, KbError>;
    /// Current metadata fields.
    async fn metadata_schema(&self) -> Result<Value, KbError>;
    /// Declare or replace metadata fields.
    async fn set_metadata_schema(&self, fields: Value) -> Result<Value, KbError>;
    /// One document's details.
    async fn get_document(&self, doc_name: &str) -> Result<Value, KbError>;
    /// One document's outline tree, paginated by `part`.
    async fn document_structure(&self, doc_name: &str, part: u64) -> Result<Value, KbError>;
    /// Page text for a page spec such as `1-3,7`.
    async fn page_content(&self, doc_name: &str, pages: &str) -> Result<Value, KbError>;
    /// Extract, summarize, and index one file.
    async fn index_document(&self, ctx: &ToolContext, args: Value) -> Result<Value, KbError>;
    /// Remove documents by name.
    async fn remove_documents(&self, doc_names: &[String]) -> Result<Value, KbError>;
    /// Collection-scoped removal; default forwards to the legacy call.
    async fn remove_documents_in(
        &self,
        doc_names: &[String],
        collection_id: Option<String>,
    ) -> Result<Value, KbError> {
        let _ = collection_id;
        self.remove_documents(doc_names).await
    }
}

fn success(value: Value) -> ToolOutcome {
    ToolOutcome::success(serde_json::to_string_pretty(&value).unwrap_or_default())
}

/// A KB result whose pages carry `index` also carries the same entries as
/// presentation metadata, so live chips and history replay see them.
fn citable_success(value: Value) -> ToolOutcome {
    let citations = value
        .get("citations")
        .and_then(Value::as_array)
        .filter(|citations| !citations.is_empty())
        .cloned();
    let content = success(value);
    match citations {
        Some(citations) => content.with_meta(json!({ "citations": citations })),
        None => content,
    }
}

fn failure(tool: &str, error: KbError) -> ToolOutcome {
    let envelope = json!({
        "error": error.message,
        "errorCode": error.code,
        "next_steps": {
            "summary": error.message,
            "options": ["Fix the arguments and retry once"]
        }
    });
    ToolOutcome::failure(
        tool,
        error.code,
        serde_json::to_string_pretty(&envelope).unwrap_or_default(),
    )
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, KbError> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| KbError::invalid(format!("{key} must be a non-empty string")))
}

fn arg_str_optional(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn doc_name_description() -> &'static str {
    "Copy the `name` field verbatim from a browse_documents or search_documents response, including the extension. If two documents share a name, the newest one is used."
}

/// `browse_documents` tool.
pub struct BrowseDocumentsTool {
    backend: Arc<dyn KbBackend>,
}

/// `search_documents` tool.
pub struct SearchDocumentsTool {
    backend: Arc<dyn KbBackend>,
}

/// `get_metadata_schema` tool.
pub struct GetMetadataSchemaTool {
    backend: Arc<dyn KbBackend>,
}

/// `set_metadata_schema` tool.
pub struct SetMetadataSchemaTool {
    backend: Arc<dyn KbBackend>,
}

/// `get_document` tool.
pub struct GetDocumentTool {
    backend: Arc<dyn KbBackend>,
}

/// `get_document_structure` tool.
pub struct GetDocumentStructureTool {
    backend: Arc<dyn KbBackend>,
}

/// `get_page_content` tool.
pub struct GetPageContentTool {
    backend: Arc<dyn KbBackend>,
}

/// `index_document` tool.
pub struct IndexDocumentTool {
    backend: Arc<dyn KbBackend>,
}

/// `remove_document` tool.
pub struct RemoveDocumentTool {
    backend: Arc<dyn KbBackend>,
}

impl BrowseDocumentsTool {
    pub fn new(backend: Arc<dyn KbBackend>) -> Self {
        Self { backend }
    }
}
impl SearchDocumentsTool {
    pub fn new(backend: Arc<dyn KbBackend>) -> Self {
        Self { backend }
    }
}
impl GetMetadataSchemaTool {
    pub fn new(backend: Arc<dyn KbBackend>) -> Self {
        Self { backend }
    }
}
impl SetMetadataSchemaTool {
    pub fn new(backend: Arc<dyn KbBackend>) -> Self {
        Self { backend }
    }
}
impl GetDocumentTool {
    pub fn new(backend: Arc<dyn KbBackend>) -> Self {
        Self { backend }
    }
}
impl GetDocumentStructureTool {
    pub fn new(backend: Arc<dyn KbBackend>) -> Self {
        Self { backend }
    }
}
impl GetPageContentTool {
    pub fn new(backend: Arc<dyn KbBackend>) -> Self {
        Self { backend }
    }
}
impl IndexDocumentTool {
    pub fn new(backend: Arc<dyn KbBackend>) -> Self {
        Self { backend }
    }
}
impl RemoveDocumentTool {
    pub fn new(backend: Arc<dyn KbBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Tool for BrowseDocumentsTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "browse_documents",
            "List indexed documents newest first. Use this to orient in the library before opening a document. Page through with `offset`.",
            json!({
                "type": "object",
                "properties": {
                    "offset": { "type": "integer", "minimum": 0, "description": "Zero-based pagination offset; pass `next_offset` from the previous response." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50, "description": "Documents per page (1-50, default 10)." },
                    "collectionId": { "type": "string", "description": "Optional knowledge-base collection id to restrict the listing." }
                }
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0);
        let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(10);
        let collection_id = arg_str_optional(&args, "collectionId");
        match self.backend.browse_in(collection_id, offset, limit).await {
            Ok(value) => success(value),
            Err(error) => failure("browse_documents", error),
        }
    }
}

#[async_trait]
impl Tool for SearchDocumentsTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "search_documents",
            "Search the knowledge base. Default mode keyword runs SQLite FTS over page text with HowNet/WordNet synonym expansion and returns matching documents with {page, snippet}. Each match carries an `index`. When a list item uses a match, put one merged citation marker after its final punctuation, e.g. `- **Fact**: ... . [1,3]`. Cite only items that use the source, not items without one. Use metadata mode when the user filters or aggregates typed fields (year, company, form type); call get_metadata_schema first to see declared fields. group_by aggregates with $count, $sum, and $avg.",
            json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Keywords for keyword mode. Synonyms are expanded automatically; search again with different wording if nothing matches." },
                    "mode": { "type": "string", "enum": ["keyword", "metadata"], "description": "keyword (default) searches page text; metadata filters/aggregates declared fields." },
                    "collectionId": { "type": "string", "description": "Optional knowledge-base collection id; filtering happens before pagination." },
                    "metadata_filter": {
                        "type": "object",
                        "description": "Metadata filter for metadata mode. Supports equality, $eq/$ne/$in/$gt/$gte/$lt/$lte, and $and/$or.",
                        "additionalProperties": true
                    },
                    "group_by": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Group filtered documents by these metadata fields; missing values group under (missing)."
                    },
                    "aggregates": {
                        "type": "object",
                        "description": "Aggregations per group: {\"page_total\": {\"$sum\": \"$pageNum\"}, \"avg_year\": {\"$avg\": \"$fiscal_year\"}}. $count is implicit. Sum and avg targets must be number fields in the schema.",
                        "additionalProperties": true
                    },
                    "sort": { "type": "integer", "enum": [1, -1], "description": "Group key order: 1 ascending (default), -1 descending." },
                    "offset": { "type": "integer", "minimum": 0, "description": "Pagination offset for documents or groups." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50, "description": "Results per page (1-50, default 10)." }
                }
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        match self.backend.search(args).await {
            Ok(value) => citable_success(value),
            Err(error) => failure("search_documents", error),
        }
    }
}

#[async_trait]
impl Tool for GetMetadataSchemaTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "get_metadata_schema",
            "Return the metadata fields declared for this library. An empty fields object means no schema has been declared yet, so metadata filtering and metadata indexing are unavailable.",
            json!({ "type": "object", "properties": {} }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
        match self.backend.metadata_schema().await {
            Ok(value) => success(value),
            Err(error) => failure("get_metadata_schema", error),
        }
    }
}

#[async_trait]
impl Tool for SetMetadataSchemaTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "set_metadata_schema",
            "Declare or replace the metadata fields for the whole library. Field types are string, number, or boolean. Replacing the schema drops document metadata keys that are not in the new schema or have a different type.",
            json!({
                "type": "object",
                "properties": {
                    "fields": {
                        "type": "object",
                        "description": "Field map, e.g. {\"year\": {\"type\": \"number\", \"description\": \"Fiscal year\"}, \"company\": {\"type\": \"string\", \"description\": \"Company name\"}}.",
                        "additionalProperties": {
                            "type": "object",
                            "properties": {
                                "type": { "type": "string", "enum": ["string", "number", "boolean"] },
                                "description": { "type": "string" }
                            },
                            "required": ["type"]
                        }
                    }
                },
                "required": ["fields"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(fields) = args.get("fields").filter(|value| value.is_object()) else {
            return failure(
                "set_metadata_schema",
                KbError::invalid("fields must be an object"),
            );
        };
        match self.backend.set_metadata_schema(fields.clone()).await {
            Ok(value) => success(value),
            Err(error) => failure("set_metadata_schema", error),
        }
    }
}

#[async_trait]
impl Tool for GetDocumentTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "get_document",
            "Check one document's description, page count, and metadata. Documents with more than 20 pages should be explored with get_document_structure before reading pages.",
            json!({
                "type": "object",
                "properties": {
                    "doc_name": { "type": "string", "minLength": 1, "description": doc_name_description() }
                },
                "required": ["doc_name"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let name = match arg_str(&args, "doc_name") {
            Ok(name) => name,
            Err(error) => return failure("get_document", error),
        };
        match self.backend.get_document(name).await {
            Ok(value) => success(value),
            Err(error) => failure("get_document", error),
        }
    }
}

#[async_trait]
impl Tool for GetDocumentStructureTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "get_document_structure",
            "Extract a document's hierarchical outline (titles, page ranges, summaries). Use this before get_page_content for documents over 20 pages; increment `part` while pagination.has_more is true.",
            json!({
                "type": "object",
                "properties": {
                    "doc_name": { "type": "string", "minLength": 1, "description": doc_name_description() },
                    "part": { "type": "integer", "minimum": 1, "description": "1-based part for large outlines; defaults to 1." }
                },
                "required": ["doc_name"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let name = match arg_str(&args, "doc_name") {
            Ok(name) => name,
            Err(error) => return failure("get_document_structure", error),
        };
        let part = args.get("part").and_then(Value::as_u64).unwrap_or(1);
        match self.backend.document_structure(name, part).await {
            Ok(value) => success(value),
            Err(error) => failure("get_document_structure", error),
        }
    }
}

#[async_trait]
impl Tool for GetPageContentTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "get_page_content",
            "Extract page text from an indexed document. Use tight, targeted page ranges, never the whole document at once. For large documents call get_document_structure first to locate sections. Each returned page carries an `index`; when an answer item uses a page, put one merged citation marker after its final punctuation, e.g. `- **Fact**: ... . [1,3]`.",
            json!({
                "type": "object",
                "properties": {
                    "doc_name": { "type": "string", "minLength": 1, "description": doc_name_description() },
                    "pages": { "type": "string", "minLength": 1, "description": "Page specification: \"5\", \"3,7,10\", \"5-10\", or \"1-3,7,9-12\"." }
                },
                "required": ["doc_name", "pages"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let name = match arg_str(&args, "doc_name") {
            Ok(name) => name,
            Err(error) => return failure("get_page_content", error),
        };
        let pages = match arg_str(&args, "pages") {
            Ok(pages) => pages,
            Err(error) => return failure("get_page_content", error),
        };
        match self.backend.page_content(name, pages).await {
            Ok(value) => citable_success(value),
            Err(error) => failure("get_page_content", error),
        }
    }
}

#[async_trait]
impl Tool for IndexDocumentTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "index_document",
            "Index a PDF, Markdown, text, DOCX, or PPTX file into the knowledge base. The app extracts text, builds an outline, and writes summaries with the current model. When the library has a metadata schema, pass matching flat metadata.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "minLength": 1, "description": "Source file path, resolved by the sandbox filesystem; a relative path resolves against the workspace." },
                    "name": { "type": "string", "description": "Document name shown in the library; defaults to the file name. A duplicate name gets a numeric suffix." },
                    "collectionId": { "type": "string", "description": "Optional target knowledge-base collection id; defaults to the default collection." },
                    "metadata": {
                        "type": "object",
                        "description": "Flat metadata using declared schema fields. Keys must exist in the schema and values must match their declared type.",
                        "additionalProperties": { "type": ["string", "number", "boolean"] }
                    }
                },
                "required": ["path"]
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        if arg_str(&args, "path").is_err() {
            return failure(
                "index_document",
                KbError::invalid("path must be a non-empty string"),
            );
        }
        match self.backend.index_document(ctx, args).await {
            Ok(value) => success(value),
            Err(error) => failure("index_document", error),
        }
    }
}

#[async_trait]
impl Tool for RemoveDocumentTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "remove_document",
            "Permanently delete documents and their search index. Only call this when the user explicitly names the documents and confirms deletion. Returns one result per requested name.",
            json!({
                "type": "object",
                "properties": {
                    "doc_names": {
                        "type": "array",
                        "items": { "type": "string", "minLength": 1 },
                        "minItems": 1,
                        "maxItems": 10,
                        "description": "Document names copied verbatim from browse_documents or search_documents; at most 10."
                    },
                    "collectionId": { "type": "string", "description": "Optional collection id; required when the same name exists in multiple collections." }
                },
                "required": ["doc_names"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(names) = args.get("doc_names").and_then(Value::as_array) else {
            return failure(
                "remove_document",
                KbError::invalid("doc_names must be a non-empty array"),
            );
        };
        let names: Vec<String> = names
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect();
        if names.is_empty()
            || names.len() > 10
            || names.len() != args["doc_names"].as_array().map(Vec::len).unwrap_or(0)
        {
            return failure(
                "remove_document",
                KbError::invalid("doc_names must be 1-10 non-empty strings"),
            );
        }
        let collection_id = arg_str_optional(&args, "collectionId");
        match self
            .backend
            .remove_documents_in(&names, collection_id)
            .await
        {
            Ok(value) => success(value),
            Err(error) => failure("remove_document", error),
        }
    }
}

/// Register all nine knowledge-base tools over one backend.
pub fn register_kb_tools(pipeline: &mut ToolPipeline, backend: Arc<dyn KbBackend>) {
    pipeline.register(Arc::new(BrowseDocumentsTool::new(backend.clone())));
    pipeline.register(Arc::new(SearchDocumentsTool::new(backend.clone())));
    pipeline.register(Arc::new(GetMetadataSchemaTool::new(backend.clone())));
    pipeline.register(Arc::new(SetMetadataSchemaTool::new(backend.clone())));
    pipeline.register(Arc::new(GetDocumentTool::new(backend.clone())));
    pipeline.register(Arc::new(GetDocumentStructureTool::new(backend.clone())));
    pipeline.register(Arc::new(GetPageContentTool::new(backend.clone())));
    pipeline.register(Arc::new(IndexDocumentTool::new(backend.clone())));
    pipeline.register(Arc::new(RemoveDocumentTool::new(backend)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{StdHostFs, StdHostShell};

    fn context() -> ToolContext {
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

    struct EchoBackend;

    #[async_trait]
    impl KbBackend for EchoBackend {
        async fn browse(&self, offset: u64, limit: u64) -> Result<Value, KbError> {
            Ok(json!({ "success": true, "offset": offset, "limit": limit }))
        }
        async fn search(&self, args: Value) -> Result<Value, KbError> {
            Ok(json!({
                "success": true,
                "args": args,
                "citations": [{ "index": 2, "kind": "kb", "docId": "kb-1", "pageNo": 3, "filename": "manual.pdf" }]
            }))
        }
        async fn metadata_schema(&self) -> Result<Value, KbError> {
            Ok(json!({ "success": true, "fields": {} }))
        }
        async fn set_metadata_schema(&self, fields: Value) -> Result<Value, KbError> {
            Ok(json!({ "success": true, "fields": fields }))
        }
        async fn get_document(&self, doc_name: &str) -> Result<Value, KbError> {
            Ok(json!({ "success": true, "name": doc_name }))
        }
        async fn document_structure(&self, doc_name: &str, part: u64) -> Result<Value, KbError> {
            Ok(json!({ "success": true, "name": doc_name, "part": part }))
        }
        async fn page_content(&self, doc_name: &str, pages: &str) -> Result<Value, KbError> {
            Ok(json!({
                "success": true,
                "name": doc_name,
                "pages": pages,
                "citations": [{ "index": 4, "kind": "kb", "docId": "kb-1", "pageNo": 3, "filename": "manual.pdf" }]
            }))
        }
        async fn index_document(&self, _ctx: &ToolContext, args: Value) -> Result<Value, KbError> {
            Ok(json!({ "success": true, "args": args }))
        }
        async fn remove_documents(&self, doc_names: &[String]) -> Result<Value, KbError> {
            Ok(json!({ "success": true, "doc_names": doc_names }))
        }
    }

    #[tokio::test]
    async fn tools_forward_arguments_and_require_contract_fields() {
        let backend: Arc<dyn KbBackend> = Arc::new(EchoBackend);
        let browse = BrowseDocumentsTool::new(backend.clone());
        let outcome = browse
            .execute(&context(), json!({ "offset": 3, "limit": 4 }))
            .await;
        let text = outcome.content[0].as_text().unwrap();
        assert!(text.contains("\"offset\": 3"), "{text}");
        assert!(text.contains("\"limit\": 4"), "{text}");

        let get = GetDocumentTool::new(backend.clone());
        let outcome = get.execute(&context(), json!({})).await;
        assert_eq!(outcome.error.unwrap().code, "INVALID_INPUT");
        assert!(outcome.content[0].as_text().unwrap().contains("errorCode"));

        let search = SearchDocumentsTool::new(backend);
        let outcome = search
            .execute(&context(), json!({ "query": "firmware" }))
            .await;
        assert!(outcome.content[0].as_text().unwrap().contains("firmware"));
    }

    #[tokio::test]
    async fn citable_tools_forward_kb_citations_as_meta() {
        let backend: Arc<dyn KbBackend> = Arc::new(EchoBackend);
        let search = SearchDocumentsTool::new(backend.clone());
        let outcome = search
            .execute(&context(), json!({ "query": "firmware" }))
            .await;
        assert_eq!(outcome.meta.as_ref().unwrap()["citations"][0]["index"], 2);
        assert_eq!(outcome.meta.as_ref().unwrap()["citations"][0]["kind"], "kb");
        let description = search.schema().description;
        assert!(description.contains("one merged citation marker after its final punctuation"));
        assert!(description.contains("Cite only items that use the source"));
        assert!(description.contains("`- **Fact**: ... . [1,3]`"));
        assert!(!description.contains("each paragraph"));

        let page = GetPageContentTool::new(backend);
        let outcome = page
            .execute(
                &context(),
                json!({ "doc_name": "manual.pdf", "pages": "3" }),
            )
            .await;
        assert_eq!(outcome.meta.as_ref().unwrap()["citations"][0]["index"], 4);
        let description = page.schema().description;
        assert!(description.contains("one merged citation marker after its final punctuation"));
        assert!(description.contains("`- **Fact**: ... . [1,3]`"));
        assert!(!description.contains("each paragraph"));
    }

    #[tokio::test]
    async fn removing_at_most_ten_names_is_enforced() {
        let tool = RemoveDocumentTool::new(Arc::new(EchoBackend));
        let outcome = tool
            .execute(&context(), json!({ "doc_names": ["a", "b"] }))
            .await;
        assert!(outcome.error.is_none());
        let too_many: Vec<String> = (0..11).map(|index| format!("d{index}")).collect();
        let outcome = tool
            .execute(&context(), json!({ "doc_names": too_many }))
            .await;
        assert_eq!(outcome.error.unwrap().code, "INVALID_INPUT");
    }
}
