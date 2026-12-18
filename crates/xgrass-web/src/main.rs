//! Browser shell: static `ui/` plus the small JSON/SSE surface.

use std::convert::Infallible;
use std::io::SeekFrom;
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use base64::Engine as _;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_stream::wrappers::BroadcastStream;
use tokio_util::io::ReaderStream;
use tower_http::services::{ServeDir, ServeFile};
use tracing::info;
use xgrass_core::{
    AttachmentInput, ChatService, Config, McpServerInput, ProviderInput, QuestionAnswer, Settings,
    WorkspaceMention,
};

#[derive(Clone)]
struct AppState {
    service: Arc<ChatService>,
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "xgrass_web=info,xgrass_core=info".into()),
        )
        .init();

    let config = match Config::from_env() {
        Ok(config) => config,
        Err(error) => {
            eprintln!("xgrass: {error}");
            std::process::exit(2);
        }
    };
    let port = config.port;
    let service = match ChatService::new(config).await {
        Ok(service) => service,
        Err(error) => {
            eprintln!("xgrass: {error}");
            std::process::exit(2);
        }
    };
    service.start();
    let state = AppState {
        service: Arc::new(service),
    };
    let shutdown_service = state.service.clone();

    let ui_dir = ui_dir();
    info!("serving UI from {}", ui_dir.display());
    let index = ui_dir.join("index.html");
    let app = Router::new()
        .route("/api/chat", post(chat))
        .route("/api/steer", post(steer))
        .route("/api/abort", post(abort))
        .route("/api/compact", post(compact))
        .route("/api/approval", post(answer_approval))
        .route("/api/question", post(answer_question))
        .route("/api/mode", post(set_mode))
        .route("/api/plan-review", post(answer_plan_review))
        .route("/api/workspace-entries", get(workspace_entries))
        .route("/api/history", get(history))
        .route("/api/tasks/{id}/preview", get(task_preview))
        .route("/api/kb/page", get(kb_page))
        .route("/api/attachment", get(attachment))
        .route("/api/attachment/open", post(open_path))
        .route("/api/attachment/reveal", post(reveal_path))
        .route("/api/meta", get(meta))
        .route("/api/schedules", get(schedules))
        .route("/api/settings", get(get_settings).post(apply_settings))
        .route("/api/browser-profile/clear", post(clear_browser_profile))
        .route("/api/providers", get(list_providers).post(save_provider))
        .route("/api/providers/select", post(select_model))
        .route("/api/providers/worker-models", post(set_worker_models))
        .route("/api/providers/{id}", delete(delete_provider))
        .route("/api/sub-agents/{id}/interrupt", post(interrupt_subagent))
        .route("/api/mcp", post(save_mcp))
        .route("/api/mcp/toggle", post(toggle_mcp))
        .route("/api/mcp/{name}", delete(delete_mcp))
        .route("/api/skills", post(create_skill))
        .route("/api/skills/toggle", post(toggle_skill))
        .route("/api/skills/open-dir", post(open_skills_dir))
        .route("/api/env-status", post(env_status))
        .route("/api/models/list", post(list_remote_models))
        .route("/api/appearance", post(apply_appearance))
        .route("/api/apps", get(apps_list))
        .route("/api/apps/get", post(apps_get))
        .route("/api/apps/start", post(apps_start))
        .route("/api/apps/stop", post(apps_stop))
        .route("/api/apps/open", post(apps_open))
        .route("/api/apps/close", post(apps_close))
        .route("/api/apps/install-zip", post(apps_install_zip))
        .route("/api/apps/export-zip", post(apps_export_zip))
        .route("/api/apps/uninstall", post(apps_uninstall))
        .route("/api/apps/send-message", post(apps_send_message))
        .route("/api/events", get(events))
        .fallback_service(ServeDir::new(ui_dir).fallback(ServeFile::new(index)))
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .with_state(state);

    let address = format!("127.0.0.1:{port}");
    let listener = match tokio::net::TcpListener::bind(&address).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("xgrass: cannot bind {address}: {error}");
            std::process::exit(2);
        }
    };
    info!("xgrass chat at http://{address}");
    tokio::select! {
        result = axum::serve(listener, app) => {
            if let Err(error) = result {
                eprintln!("xgrass: server stopped: {error}");
            }
        }
        _ = tokio::signal::ctrl_c() => {
            info!("shutting down: stopping app processes and gateway");
            shutdown_service.shutdown_capabilities().await;
        }
    }
}

#[derive(Debug, Deserialize)]
struct ChatRequest {
    text: String,
    #[serde(default)]
    attachments: Vec<AttachmentInput>,
    #[serde(default)]
    mentions: Vec<WorkspaceMention>,
    /// Abort the active run and start this message as a fresh turn.
    #[serde(default)]
    now: bool,
    /// The message was composed with the `/计划` chip.
    #[serde(default)]
    plan: bool,
}

async fn chat(
    State(state): State<AppState>,
    Json(request): Json<ChatRequest>,
) -> impl IntoResponse {
    let result = if request.now {
        state
            .service
            .send_user_message_now(
                request.text,
                request.attachments,
                request.mentions,
                request.plan,
            )
            .await
    } else {
        state.service.send_user_message(
            request.text,
            request.attachments,
            request.mentions,
            request.plan,
        )
    };
    match result {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": error })),
        ),
    }
}

async fn steer(
    State(state): State<AppState>,
    Json(request): Json<ChatRequest>,
) -> impl IntoResponse {
    match state.service.steer_user_message(
        request.text,
        request.attachments,
        request.mentions,
        request.plan,
    ) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": error })),
        ),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppearanceRequest {
    theme: Option<String>,
    palette: Option<String>,
    locale: Option<String>,
    busy_send: Option<String>,
    after_dispatch: Option<String>,
    on_crash_tasks: Option<String>,
    on_interrupt: Option<String>,
    font_size: Option<u32>,
    transcript_view: Option<String>,
    collapse_timing: Option<String>,
    folded_replies: Option<String>,
    image_read: Option<String>,
    screenshot_shortcut: Option<String>,
    multi_task: Option<String>,
    app_split_ratio: Option<f64>,
}

async fn apply_appearance(
    State(state): State<AppState>,
    Json(request): Json<AppearanceRequest>,
) -> impl IntoResponse {
    match state.service.save_appearance(
        request.theme,
        request.palette,
        request.locale,
        request.busy_send,
        request.after_dispatch,
        request.on_crash_tasks,
        request.on_interrupt,
        request.font_size,
        request.transcript_view,
        request.collapse_timing,
        request.folded_replies,
        request.image_read,
        request.screenshot_shortcut,
        request.multi_task,
        request.app_split_ratio,
    ) {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

fn app_ok<T: Serialize>(value: &T) -> Response {
    match serde_json::to_value(value) {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": error.to_string() })),
        )
            .into_response(),
    }
}

fn app_error(error: impl ToString) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "error": error.to_string() })),
    )
        .into_response()
}

async fn apps_list(State(state): State<AppState>) -> Response {
    app_ok(&state.service.apps_list())
}

#[derive(Debug, Deserialize)]
struct AppKeyRequest {
    key: String,
}

async fn apps_get(State(state): State<AppState>, Json(request): Json<AppKeyRequest>) -> Response {
    match state.service.apps_get(&request.key) {
        Ok(value) => app_ok(&value),
        Err(error) => app_error(error),
    }
}

async fn apps_start(State(state): State<AppState>, Json(request): Json<AppKeyRequest>) -> Response {
    match state.service.apps_start(&request.key).await {
        Ok(value) => app_ok(&value),
        Err(error) => app_error(error),
    }
}

async fn apps_stop(State(state): State<AppState>, Json(request): Json<AppKeyRequest>) -> Response {
    match state.service.apps_stop(&request.key).await {
        Ok(value) => app_ok(&value),
        Err(error) => app_error(error),
    }
}

async fn apps_open(State(state): State<AppState>, Json(request): Json<AppKeyRequest>) -> Response {
    match state.service.apps_open(&request.key).await {
        Ok(value) => app_ok(&value),
        Err(error) => app_error(error),
    }
}

async fn apps_close(State(state): State<AppState>, Json(request): Json<AppKeyRequest>) -> Response {
    match state.service.apps_close(&request.key) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))).into_response(),
        Err(error) => app_error(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppInstallZipRequest {
    #[serde(default)]
    data: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    task_id: Option<i64>,
}

async fn apps_install_zip(
    State(state): State<AppState>,
    Json(request): Json<AppInstallZipRequest>,
) -> Response {
    let result = if !request.data.is_empty() {
        match base64::engine::general_purpose::STANDARD.decode(request.data) {
            Ok(bytes) => {
                state
                    .service
                    .apps_install_zip(&bytes, request.task_id)
                    .await
            }
            Err(error) => Err(format!("invalid zip data: {error}")),
        }
    } else if let Some(path) = request.path {
        state
            .service
            .apps_install_zip_path(&path, request.task_id)
            .await
    } else {
        Err("missing zip data".into())
    };
    match result {
        Ok(value) => app_ok(&value),
        Err(error) => app_error(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppExportZipRequest {
    key: String,
    #[serde(default)]
    destination: Option<String>,
}

async fn apps_export_zip(
    State(state): State<AppState>,
    Json(request): Json<AppExportZipRequest>,
) -> Response {
    if let Some(destination) = request.destination.filter(|value| !value.trim().is_empty()) {
        return match state.service.apps_export_zip(&request.key, &destination) {
            Ok(value) => app_ok(&value),
            Err(error) => app_error(error),
        };
    }
    match state.service.apps_export_zip_bytes(&request.key) {
        Ok((file_name, bytes)) => (
            StatusCode::OK,
            Json(json!({
                "fileName": file_name,
                "data": base64::engine::general_purpose::STANDARD.encode(bytes),
            })),
        )
            .into_response(),
        Err(error) => app_error(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppUninstallRequest {
    key: String,
    #[serde(default)]
    purge_data: bool,
}

async fn apps_uninstall(
    State(state): State<AppState>,
    Json(request): Json<AppUninstallRequest>,
) -> Response {
    match state
        .service
        .apps_uninstall(&request.key, request.purge_data)
        .await
    {
        Ok(value) => app_ok(&value),
        Err(error) => app_error(error),
    }
}

#[derive(Debug, Deserialize)]
struct AppSendMessageRequest {
    key: String,
    text: String,
    #[serde(default)]
    markdown: Option<String>,
    #[serde(default)]
    metadata: Option<Value>,
}

async fn apps_send_message(
    State(state): State<AppState>,
    Json(request): Json<AppSendMessageRequest>,
) -> Response {
    match state.service.apps_send_message(
        &request.key,
        request.text,
        request.markdown,
        request.metadata,
    ) {
        Ok(value) => app_ok(&value),
        Err(error) => app_error(error),
    }
}

async fn abort(State(state): State<AppState>) -> Json<Value> {
    state.service.abort();
    Json(json!({ "ok": true }))
}

async fn compact(State(state): State<AppState>) -> impl IntoResponse {
    match state.service.compact_now().await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": error })),
        ),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApprovalAnswer {
    request_id: String,
    allowed: bool,
    #[serde(default)]
    always: bool,
}

async fn answer_approval(
    State(state): State<AppState>,
    Json(answer): Json<ApprovalAnswer>,
) -> impl IntoResponse {
    match state
        .service
        .answer_approval(&answer.request_id, answer.allowed, answer.always)
    {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": error })),
        ),
    }
}

#[derive(Debug, Deserialize)]
struct ModeRequest {
    active: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlanReviewRequest {
    request_id: String,
    approved: bool,
    #[serde(default)]
    feedback: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WorkspaceEntriesQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuestionAnswerRequest {
    request_id: String,
    #[serde(default)]
    answers: Vec<QuestionAnswer>,
    #[serde(default)]
    cancelled: bool,
}

async fn answer_question(
    State(state): State<AppState>,
    Json(answer): Json<QuestionAnswerRequest>,
) -> impl IntoResponse {
    let result = if answer.cancelled {
        state.service.cancel_question(&answer.request_id)
    } else {
        state
            .service
            .answer_question(&answer.request_id, answer.answers)
    };
    match result {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": error })),
        ),
    }
}

#[derive(Debug, Deserialize)]
struct HistoryQuery {
    #[serde(rename = "beforeSeq")]
    before_seq: Option<u64>,
}

async fn history(State(state): State<AppState>, Query(query): Query<HistoryQuery>) -> Json<Value> {
    Json(match query.before_seq {
        Some(before_seq) => state.service.history_older(before_seq),
        None => state.service.history(),
    })
}

#[derive(Debug, Deserialize)]
struct KbPageQuery {
    #[serde(rename = "docId")]
    doc_id: String,
    page: u32,
}

async fn task_preview(State(state): State<AppState>, Path(id): Path<i64>) -> impl IntoResponse {
    match state.service.task_preview(id) {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn kb_page(
    State(state): State<AppState>,
    Query(query): Query<KbPageQuery>,
) -> impl IntoResponse {
    match state.service.kb_page(&query.doc_id, query.page) {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

#[derive(Debug, Deserialize)]
struct AttachmentQuery {
    path: String,
}

/// Read one attachment file for a preview. Only paths inside the agent's
/// uploads or workspace folders are exposed; everything else is a 404 so the
/// URL cannot be used to probe the filesystem. Audio and video requests may
/// carry a single byte range so the native players can seek.
async fn attachment(
    State(state): State<AppState>,
    Query(query): Query<AttachmentQuery>,
    headers: HeaderMap,
) -> Response {
    const MAX_BYTES: u64 = 64 * 1024 * 1024;

    let not_found = || {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "attachment not found" })),
        )
            .into_response()
    };
    let Ok(path) = state.service.attachment_path(&query.path) else {
        return not_found();
    };
    let Some(mime) = attachment_mime(&path) else {
        return (
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Json(json!({ "error": "attachment type cannot be previewed" })),
        )
            .into_response();
    };
    let metadata = match tokio::fs::metadata(&path).await {
        Ok(metadata) if metadata.len() > MAX_BYTES => {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(json!({ "error": "attachment is too large to preview" })),
            )
                .into_response();
        }
        Ok(metadata) if !metadata.is_file() => return not_found(),
        Ok(metadata) => metadata,
        Err(_) => return not_found(),
    };
    let total = metadata.len();
    let range = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
        .map(|value| parse_range(value, total));
    let (status, start, end) = match range {
        None => (StatusCode::OK, 0, total.saturating_sub(1)),
        Some(Some((start, end))) => (StatusCode::PARTIAL_CONTENT, start, end),
        Some(None) => {
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
            response.headers_mut().insert(
                header::CONTENT_RANGE,
                HeaderValue::from_str(&format!("bytes */{total}"))
                    .unwrap_or(HeaderValue::from_static("bytes */*")),
            );
            return response;
        }
    };
    let length = if total == 0 { 0 } else { end - start + 1 };
    let body = if total == 0 {
        Body::empty()
    } else {
        let mut file = match tokio::fs::File::open(&path).await {
            Ok(file) => file,
            Err(_) => return not_found(),
        };
        if start > 0 && file.seek(SeekFrom::Start(start)).await.is_err() {
            return not_found();
        }
        Body::from_stream(ReaderStream::new(file.take(length)))
    };
    let mut response = Response::new(body);
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&length.to_string()).unwrap_or(HeaderValue::from_static("0")),
    );
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if status == StatusCode::PARTIAL_CONTENT {
        headers.insert(
            header::CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes {start}-{end}/{total}"))
                .unwrap_or(HeaderValue::from_static("bytes */*")),
        );
    }
    let disposition = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| {
            format!(
                "inline; filename=\"{}\"",
                name.replace(|c: char| matches!(c, '"' | '\\' | '\r' | '\n'), "_")
            )
        })
        .filter(|value| value.is_ascii())
        .unwrap_or_else(|| "inline".to_string());
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=3600"),
    );
    response
}

#[derive(Debug, Deserialize)]
struct OpenPathRequest {
    path: String,
}

async fn open_path(
    State(state): State<AppState>,
    Json(request): Json<OpenPathRequest>,
) -> impl IntoResponse {
    match state.service.open_path(&request.path) {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn reveal_path(
    State(state): State<AppState>,
    Json(request): Json<OpenPathRequest>,
) -> impl IntoResponse {
    match state.service.reveal_path(&request.path) {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

/// Parse one `bytes=start-end`, `bytes=start-`, or `bytes=-suffix` range.
/// Returns `None` when the range is syntactically invalid or unsatisfiable.
fn parse_range(value: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = value.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (start, end) = first.split_once('-')?;
    let start = start.trim();
    let end = end.trim();
    if start.is_empty() {
        let suffix: u64 = end.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: u64 = start.parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if end.is_empty() {
        total - 1
    } else {
        end.parse::<u64>().ok()?.min(total - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

/// Content type for every attachment kind the preview overlay supports.
fn attachment_mime(path: &std::path::Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        // Images
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        // Audio
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "opus" | "weba" => "audio/ogg",
        "mid" | "midi" => "audio/midi",
        // Video
        "mp4" => "video/mp4",
        "m4v" => "video/x-m4v",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "ogv" => "video/ogg",
        "wmv" => "video/x-ms-wmv",
        "flv" => "video/x-flv",
        "3gp" => "video/3gpp",
        // Documents
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        // Text and code
        "json" | "jsonc" => "application/json",
        "xml" => "application/xml",
        "csv" => "text/csv; charset=utf-8",
        "md" | "markdown" | "txt" | "text" | "toml" | "yaml" | "yml" | "log" | "ini" | "conf"
        | "cfg" | "env" | "html" | "htm" | "css" | "scss" | "less" | "js" | "jsx" | "ts"
        | "tsx" | "mjs" | "cjs" | "vue" | "svelte" | "py" | "rs" | "go" | "java" | "kt" | "kts"
        | "c" | "cc" | "cpp" | "h" | "hpp" | "cs" | "rb" | "php" | "swift" | "sh" | "bash"
        | "zsh" | "ps1" | "bat" | "sql" | "r" | "lua" | "pl" | "pm" | "dart" | "scala" | "clj"
        | "ex" | "exs" | "hs" | "fs" | "vb" | "graphql" | "gql" | "proto" | "hcl" | "tf"
        | "nix" | "gradle" | "mk" | "tsv" => "text/plain; charset=utf-8",
        _ => return None,
    })
}

async fn meta(State(state): State<AppState>) -> Json<Value> {
    Json(state.service.meta())
}

async fn schedules(State(state): State<AppState>) -> Json<Value> {
    Json(json!({ "schedules": state.service.schedules() }))
}

async fn get_settings(State(state): State<AppState>) -> Json<Value> {
    Json(state.service.settings())
}

async fn apply_settings(
    State(state): State<AppState>,
    Json(settings): Json<Settings>,
) -> impl IntoResponse {
    match state.service.apply_settings(settings).await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn clear_browser_profile(State(state): State<AppState>) -> impl IntoResponse {
    match state.service.clear_browser_profile().await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn list_providers(State(state): State<AppState>) -> Json<Value> {
    Json(state.service.providers())
}

#[derive(Debug, Deserialize)]
struct EnvStatusRequest {
    #[serde(default)]
    names: Vec<String>,
}

async fn env_status(
    State(state): State<AppState>,
    Json(request): Json<EnvStatusRequest>,
) -> Json<Value> {
    Json(state.service.env_status(request.names))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteModelsRequest {
    #[serde(default)]
    base_url: String,
    api_key: Option<String>,
    provider_id: Option<String>,
}

async fn list_remote_models(
    State(state): State<AppState>,
    Json(request): Json<RemoteModelsRequest>,
) -> impl IntoResponse {
    match state
        .service
        .list_remote_models(&request.base_url, request.api_key, request.provider_id)
        .await
    {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn save_provider(
    State(state): State<AppState>,
    Json(provider): Json<ProviderInput>,
) -> impl IntoResponse {
    match state.service.save_provider(provider).await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn delete_provider(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    match state.service.delete_provider(&id).await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

#[derive(Debug, Deserialize)]
struct SelectModelRequest {
    provider: String,
    model: String,
}

async fn select_model(
    State(state): State<AppState>,
    Json(request): Json<SelectModelRequest>,
) -> impl IntoResponse {
    match state
        .service
        .select_model(&request.provider, &request.model)
        .await
    {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

#[derive(Debug, Deserialize)]
struct WorkerModelsRequest {
    #[serde(default)]
    models: Vec<xgrass_core::WorkerModel>,
}

async fn set_worker_models(
    State(state): State<AppState>,
    Json(request): Json<WorkerModelsRequest>,
) -> impl IntoResponse {
    match state.service.set_worker_models(request.models) {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn interrupt_subagent(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> impl IntoResponse {
    match state.service.interrupt_subagent(id).await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn save_mcp(
    State(state): State<AppState>,
    Json(server): Json<McpServerInput>,
) -> impl IntoResponse {
    match state.service.save_mcp(server).await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

#[derive(Debug, Deserialize)]
struct ToggleMcpRequest {
    name: String,
    enabled: bool,
}

async fn toggle_mcp(
    State(state): State<AppState>,
    Json(request): Json<ToggleMcpRequest>,
) -> impl IntoResponse {
    match state
        .service
        .toggle_mcp(&request.name, request.enabled)
        .await
    {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn delete_mcp(State(state): State<AppState>, Path(name): Path<String>) -> impl IntoResponse {
    match state.service.delete_mcp(&name).await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

#[derive(Debug, Deserialize)]
struct CreateSkillRequest {
    name: String,
}

async fn create_skill(
    State(state): State<AppState>,
    Json(request): Json<CreateSkillRequest>,
) -> impl IntoResponse {
    match state.service.create_skill(&request.name).await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

#[derive(Debug, Deserialize)]
struct ToggleSkillRequest {
    name: String,
    disabled: bool,
}

async fn set_mode(
    State(state): State<AppState>,
    Json(request): Json<ModeRequest>,
) -> impl IntoResponse {
    (StatusCode::OK, Json(state.service.set_mode(request.active)))
}

async fn answer_plan_review(
    State(state): State<AppState>,
    Json(request): Json<PlanReviewRequest>,
) -> impl IntoResponse {
    match state
        .service
        .answer_plan_review(&request.request_id, request.approved, request.feedback)
    {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn workspace_entries(
    State(state): State<AppState>,
    Query(query): Query<WorkspaceEntriesQuery>,
) -> impl IntoResponse {
    match state
        .service
        .workspace_entries(query.q, query.limit.unwrap_or(50))
        .await
    {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn toggle_skill(
    State(state): State<AppState>,
    Json(request): Json<ToggleSkillRequest>,
) -> impl IntoResponse {
    match state
        .service
        .toggle_skill(&request.name, request.disabled)
        .await
    {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn open_skills_dir(State(state): State<AppState>) -> impl IntoResponse {
    match state.service.open_skills_dir() {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn events(
    State(state): State<AppState>,
) -> Sse<impl futures::Stream<Item = Result<Event, Infallible>>> {
    let receiver = state.service.subscribe();
    let stream = BroadcastStream::new(receiver).filter_map(|item| async move {
        match item {
            Ok(event) => Some(Ok(Event::default().data(event.to_json()))),
            Err(_) => None,
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

fn ui_dir() -> PathBuf {
    if let Ok(value) = std::env::var("XGRASS_UI_DIR") {
        if !value.trim().is_empty() {
            return PathBuf::from(value);
        }
    }
    let local = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../ui/dist");
    if local.is_dir() {
        return local;
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("ui/dist")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_support_closed_open_and_suffix_forms() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=990-2000", 1000), Some((990, 999)));
        assert_eq!(parse_range("bytes=1000-", 1000), None);
        assert_eq!(parse_range("bytes=9-1", 1000), None);
        assert_eq!(parse_range("items=0-1", 1000), None);
    }

    #[test]
    fn preview_types_map_to_mime() {
        assert_eq!(
            attachment_mime(std::path::Path::new("a.mp3")),
            Some("audio/mpeg")
        );
        assert_eq!(
            attachment_mime(std::path::Path::new("a.pdf")),
            Some("application/pdf")
        );
        assert!(attachment_mime(std::path::Path::new("a.docx")).is_some());
        assert!(attachment_mime(std::path::Path::new("a.exe")).is_none());
    }
}
