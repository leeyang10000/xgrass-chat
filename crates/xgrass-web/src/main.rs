//! Browser shell: static `ui/` plus the small JSON/SSE surface.

use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::IntoResponse;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio_stream::wrappers::BroadcastStream;
use tower_http::services::{ServeDir, ServeFile};
use tracing::info;
use xgrass_core::{AttachmentInput, ChatService, Config, ProviderInput, QuestionAnswer, Settings};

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
        .route("/api/history", get(history))
        .route("/api/meta", get(meta))
        .route("/api/schedules", get(schedules))
        .route("/api/settings", get(get_settings).post(apply_settings))
        .route("/api/providers", get(list_providers).post(save_provider))
        .route("/api/providers/select", post(select_model))
        .route("/api/providers/{id}", delete(delete_provider))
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
            .send_user_message_now(request.text, request.attachments)
            .await
    } else {
        state
            .service
            .send_user_message(request.text, request.attachments)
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
        .steer_user_message(request.text, request.attachments)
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
