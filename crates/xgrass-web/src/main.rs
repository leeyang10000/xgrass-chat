//! Browser shell: static `ui/` plus the small JSON/SSE surface.

use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio_stream::wrappers::BroadcastStream;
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

    let ui_dir = ui_dir();
    info!("serving UI from {}", ui_dir.display());
    let index = ui_dir.join("index.html");
    let app = Router::new()
        .route("/api/chat", post(chat))
        .route("/api/steer", post(steer))
        .route("/api/abort", post(abort))
        .route("/api/approval", post(answer_approval))
        .route("/api/question", post(answer_question))
        .route("/api/mode", post(set_mode))
        .route("/api/plan-review", post(answer_plan_review))
        .route("/api/user-terminals", get(user_terminal_list))
        .route("/api/user-terminals/create", post(user_terminal_create))
        .route("/api/user-terminals/input", post(user_terminal_input))
        .route("/api/user-terminals/write", post(user_terminal_write))
        .route("/api/user-terminals/read", post(user_terminal_read))
        .route("/api/user-terminals/snapshot", post(user_terminal_snapshot))
        .route("/api/user-terminals/resize", post(user_terminal_resize))
        .route("/api/user-terminals/close", post(user_terminal_close))
        .route("/api/workspace-entries", get(workspace_entries))
        .route("/api/history", get(history))
        .route("/api/attachment", get(attachment))
        .route("/api/meta", get(meta))
        .route("/api/schedules", get(schedules))
        .route("/api/settings", get(get_settings).post(apply_settings))
        .route("/api/providers", get(list_providers).post(save_provider))
        .route("/api/providers/select", post(select_model))
        .route("/api/providers/{id}", delete(delete_provider))
        .route("/api/mcp", post(save_mcp))
        .route("/api/mcp/toggle", post(toggle_mcp))
        .route("/api/mcp/{name}", delete(delete_mcp))
        .route("/api/skills", post(create_skill))
        .route("/api/skills/toggle", post(toggle_skill))
        .route("/api/skills/open-dir", post(open_skills_dir))
        .route("/api/env-status", post(env_status))
        .route("/api/models/list", post(list_remote_models))
        .route("/api/appearance", post(apply_appearance))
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
    if let Err(error) = axum::serve(listener, app).await {
        eprintln!("xgrass: server stopped: {error}");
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
}

async fn chat(
    State(state): State<AppState>,
    Json(request): Json<ChatRequest>,
) -> impl IntoResponse {
    let result = if request.now {
        state
            .service
            .send_user_message_now(request.text, request.attachments, request.mentions)
            .await
    } else {
        state
            .service
            .send_user_message(request.text, request.attachments, request.mentions)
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
    match state
        .service
        .steer_user_message(request.text, request.attachments, request.mentions)
    {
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
    font_size: Option<u32>,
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
        request.font_size,
    ) {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn abort(State(state): State<AppState>) -> Json<Value> {
    state.service.abort();
    Json(json!({ "ok": true }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApprovalAnswer {
    request_id: String,
    allowed: bool,
}

async fn answer_approval(
    State(state): State<AppState>,
    Json(answer): Json<ApprovalAnswer>,
) -> impl IntoResponse {
    match state
        .service
        .answer_approval(&answer.request_id, answer.allowed)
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
#[serde(rename_all = "camelCase")]
struct UserTerminalCreateRequest {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserTerminalInputRequest {
    id: String,
    text: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserTerminalReadRequest {
    id: String,
    #[serde(default)]
    lines: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserTerminalCloseRequest {
    id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserTerminalSnapshotRequest {
    id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserTerminalResizeRequest {
    id: String,
    cols: u16,
    rows: u16,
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

async fn history(State(state): State<AppState>) -> Json<Value> {
    Json(state.service.history())
}

#[derive(Debug, Deserialize)]
struct AttachmentQuery {
    path: String,
}

/// Read one attachment file for an `<img>` preview. Only images inside the
/// agent's uploads or workspace folders are exposed; everything else is a 404
/// so the URL cannot be used to probe the filesystem.
async fn attachment(
    State(state): State<AppState>,
    Query(query): Query<AttachmentQuery>,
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
    let Some(mime) = image_mime(&path) else {
        return (
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Json(json!({ "error": "attachment is not a previewable image" })),
        )
            .into_response();
    };
    match tokio::fs::metadata(&path).await {
        Ok(metadata) if metadata.len() > MAX_BYTES => {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(json!({ "error": "attachment is too large to preview" })),
            )
                .into_response();
        }
        Ok(metadata) if !metadata.is_file() => return not_found(),
        Ok(_) => {}
        Err(_) => return not_found(),
    }
    let Ok(bytes) = tokio::fs::read(&path).await else {
        return not_found();
    };
    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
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

/// Content type for the image extensions the transcript renders as thumbs.
fn image_mime(path: &std::path::Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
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
    match state.service.answer_plan_review(
        &request.request_id,
        request.approved,
        request.feedback,
    ) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn user_terminal_list(State(state): State<AppState>) -> impl IntoResponse {
    (StatusCode::OK, Json(state.service.user_terminal_list()))
}

async fn user_terminal_create(
    State(state): State<AppState>,
    Json(request): Json<UserTerminalCreateRequest>,
) -> impl IntoResponse {
    match state.service.user_terminal_create(request.name) {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn user_terminal_input(
    State(state): State<AppState>,
    Json(request): Json<UserTerminalInputRequest>,
) -> impl IntoResponse {
    match state.service.user_terminal_input(&request.id, &request.text) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn user_terminal_write(
    State(state): State<AppState>,
    Json(request): Json<UserTerminalInputRequest>,
) -> impl IntoResponse {
    match state.service.user_terminal_write(&request.id, &request.text) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn user_terminal_read(
    State(state): State<AppState>,
    Json(request): Json<UserTerminalReadRequest>,
) -> impl IntoResponse {
    match state
        .service
        .user_terminal_read(&request.id, request.lines.unwrap_or(500).clamp(1, 4000))
    {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn user_terminal_snapshot(
    State(state): State<AppState>,
    Json(request): Json<UserTerminalSnapshotRequest>,
) -> impl IntoResponse {
    match state.service.user_terminal_snapshot(&request.id) {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn user_terminal_resize(
    State(state): State<AppState>,
    Json(request): Json<UserTerminalResizeRequest>,
) -> impl IntoResponse {
    match state
        .service
        .user_terminal_resize(&request.id, request.cols, request.rows)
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

async fn user_terminal_close(
    State(state): State<AppState>,
    Json(request): Json<UserTerminalCloseRequest>,
) -> impl IntoResponse {
    state.service.user_terminal_close(&request.id);
    (StatusCode::OK, Json(json!({ "ok": true })))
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
