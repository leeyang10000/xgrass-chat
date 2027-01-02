//! Download and start Local Models graphs when chat TTS or ASR is used
//! before the user has opened that app.

use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tracing::warn;
use xgrass_app::AppStatus;

use crate::chat::ChatService;

const LOCAL_MODELS_KEY: &str = "release:local-models";
const STATE_PATH: &str = "/apps/release/local-models/local-models/v1/state";
const ACTION_PREFIX: &str = "/apps/release/local-models/local-models/v1/actions";

const APP_WAIT: Duration = Duration::from_secs(60);
const DOWNLOAD_WAIT: Duration = Duration::from_secs(30 * 60);
const START_WAIT: Duration = Duration::from_secs(180);
const HOST_WAIT: Duration = Duration::from_secs(90);
const POLL: Duration = Duration::from_millis(400);

#[derive(Clone, Copy)]
pub(crate) enum VoiceKind {
    Tts,
    Asr,
}

impl VoiceKind {
    fn catalog_id(self) -> &'static str {
        match self {
            Self::Tts => "mili-tts",
            Self::Asr => "sensevoice-small",
        }
    }

    fn runtime_id(self) -> &'static str {
        match self {
            Self::Tts => "host-mili-tts",
            Self::Asr => "host-onnxruntime",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Tts => "mili-tts",
            Self::Asr => "SenseVoice",
        }
    }

    fn family(self) -> &'static str {
        match self {
            Self::Tts => "mili",
            Self::Asr => "sensevoice",
        }
    }

    fn engine(self) -> &'static str {
        match self {
            Self::Tts => "mili-tts",
            Self::Asr => "onnxruntime",
        }
    }
}

pub(crate) async fn ensure(service: &ChatService, kind: VoiceKind) -> Result<Value, String> {
    let started = Instant::now();
    if voice_host_ready(service, kind).await {
        return Ok(with_prepared(
            voice_status(service, kind).await,
            started.elapsed() > Duration::from_millis(300),
        ));
    }
    let _guard = service.voice_ensure_lock(kind).lock().await;
    if voice_host_ready(service, kind).await {
        return Ok(with_prepared(
            voice_status(service, kind).await,
            started.elapsed() > Duration::from_millis(300),
        ));
    }

    start_local_models(service).await?;
    let client = loopback_client()?;
    let port = wait_gateway_port(service).await?;
    wait_app_state(&client, port).await?;
    let model_id = ensure_catalog_model(&client, port, kind).await?;
    ensure_engine(service, &client, port, kind, &model_id).await?;
    wait_host_ready(service, kind).await?;
    Ok(with_prepared(voice_status(service, kind).await, true))
}

fn with_prepared(mut status: Value, prepared: bool) -> Value {
    if let Some(object) = status.as_object_mut() {
        object.insert("prepared".into(), json!(prepared));
    }
    status
}

fn status_loaded(status: &Value) -> bool {
    status.get("loaded").and_then(Value::as_bool) == Some(true)
        || status.get("ready").and_then(Value::as_bool) == Some(true)
}

#[cfg_attr(not(test), allow(dead_code))]
fn status_busy(status: &Value) -> bool {
    status.get("busy").and_then(Value::as_bool) == Some(true)
}

async fn voice_host_ready(service: &ChatService, kind: VoiceKind) -> bool {
    status_loaded(&voice_status(service, kind).await)
}

async fn voice_status(service: &ChatService, kind: VoiceKind) -> Value {
    match kind {
        VoiceKind::Tts => service.tts_status().await,
        VoiceKind::Asr => service.asr_status().await,
    }
}

async fn start_local_models(service: &ChatService) -> Result<(), String> {
    let running = service
        .apps_get(LOCAL_MODELS_KEY)
        .ok()
        .is_some_and(|app| app.status == AppStatus::Running);
    if running {
        return Ok(());
    }
    service
        .apps_start(LOCAL_MODELS_KEY)
        .await
        .map_err(|error| format!("start Local Models: {error}"))?;
    Ok(())
}

async fn wait_gateway_port(service: &ChatService) -> Result<u16, String> {
    wait_until(APP_WAIT, "Local Models gateway is not running", || {
        std::future::ready(service.app_gateway_port())
    })
    .await
}

async fn wait_app_state(client: &reqwest::Client, port: u16) -> Result<Value, String> {
    wait_until(APP_WAIT, "Local Models is not ready", || async {
        match get_json(client, port, STATE_PATH).await {
            Ok(value) => Some(value),
            Err(error) => {
                warn!("local-models state: {error}");
                None
            }
        }
    })
    .await
}

async fn ensure_catalog_model(
    client: &reqwest::Client,
    port: u16,
    kind: VoiceKind,
) -> Result<String, String> {
    let catalog_id = kind.catalog_id();
    if let Some(model_id) =
        ready_catalog_model_id(&state_models(client, port).await?, catalog_id, kind)
    {
        return Ok(model_id);
    }

    let started = rpc(
        client,
        port,
        "model_download",
        json!({ "catalog_id": catalog_id }),
    )
    .await;
    match started {
        Ok(operation) => {
            wait_operation(client, port, &operation, DOWNLOAD_WAIT, kind.label()).await?;
        }
        Err(error) if is_busy(&error) => {
            warn!("{} download busy: {error}", kind.label());
        }
        Err(error) => return Err(format!("download {}: {error}", kind.label())),
    }

    wait_until(
        DOWNLOAD_WAIT,
        &format!("{} download did not finish", kind.label()),
        || async {
            ready_catalog_model_id(&state_models(client, port).await.ok()?, catalog_id, kind)
        },
    )
    .await
}

async fn ensure_engine(
    service: &ChatService,
    client: &reqwest::Client,
    port: u16,
    kind: VoiceKind,
    model_id: &str,
) -> Result<(), String> {
    let runtime_id = kind.runtime_id();
    if instance_ready(&engine_instances(client, port).await?, runtime_id, model_id)
        || voice_host_ready(service, kind).await
    {
        return Ok(());
    }
    if let Some(instance) = matching_instance(&engine_instances(client, port).await?, runtime_id, model_id)
    {
        let status = instance.get("status").and_then(Value::as_str).unwrap_or("");
        if status == "starting" {
            wait_engine_ready(service, client, port, kind, model_id).await?;
            return Ok(());
        }
    }

    tracing::info!(
        runtime_id,
        model_id,
        "voice ensure starting {}",
        kind.label()
    );
    let started = rpc(
        client,
        port,
        "engine_start",
        json!({
            "runtime_id": runtime_id,
            "model_ids": [model_id],
        }),
    )
    .await;
    match started {
        Ok(operation) => {
            wait_operation(client, port, &operation, START_WAIT, kind.label()).await?;
        }
        Err(error) if is_busy(&error) => {
            warn!("{} engine start busy: {error}", kind.label());
        }
        Err(error) => return Err(format!("start {}: {error}", kind.label())),
    }
    wait_engine_ready(service, client, port, kind, model_id).await
}

async fn wait_engine_ready(
    service: &ChatService,
    client: &reqwest::Client,
    port: u16,
    kind: VoiceKind,
    model_id: &str,
) -> Result<(), String> {
    let runtime_id = kind.runtime_id();
    let label = kind.label();
    let deadline = Instant::now() + START_WAIT;
    loop {
        if voice_host_ready(service, kind).await {
            return Ok(());
        }
        let instances = match engine_instances(client, port).await {
            Ok(value) => value,
            Err(error) => {
                warn!("{label} engine status: {error}");
                json!([])
            }
        };
        if instance_ready(&instances, runtime_id, model_id) {
            return Ok(());
        }
        if let Some(instance) = matching_instance(&instances, runtime_id, model_id) {
            if instance.get("status").and_then(Value::as_str) == Some("failed") {
                let error = instance
                    .get("error")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .unwrap_or("failed");
                return Err(format!("{label} engine failed: {error}"));
            }
        }
        if Instant::now() >= deadline {
            return Err(format!("{label} engine did not become ready"));
        }
        tokio::time::sleep(POLL).await;
    }
}

async fn wait_host_ready(service: &ChatService, kind: VoiceKind) -> Result<(), String> {
    wait_until(
        HOST_WAIT,
        &format!("{} host did not become ready", kind.label()),
        || async { voice_host_ready(service, kind).await.then_some(()) },
    )
    .await
}

async fn wait_operation(
    client: &reqwest::Client,
    port: u16,
    operation: &Value,
    limit: Duration,
    label: &str,
) -> Result<Value, String> {
    if let Some(done) = operation_outcome(operation)? {
        return Ok(done);
    }
    let operation_id = operation
        .get("operation_id")
        .or_else(|| operation.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{label} operation id is missing"))?
        .to_string();
    wait_until(limit, &format!("{label} operation timed out"), || async {
        let current = rpc(
            client,
            port,
            "operation_status",
            json!({ "operation_id": operation_id }),
        )
        .await
        .ok()?;
        match operation_outcome(&current) {
            Ok(Some(done)) => Some(Ok(done)),
            Ok(None) => None,
            Err(error) => Some(Err(error)),
        }
    })
    .await?
}

fn operation_outcome(operation: &Value) -> Result<Option<Value>, String> {
    let status = operation
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("");
    match status {
        "completed" => Ok(Some(
            operation
                .get("result")
                .cloned()
                .unwrap_or_else(|| json!({})),
        )),
        "running" | "pending_approval" | "" => {
            if status == "pending_approval" {
                return Err("Local Models is waiting for approval".into());
            }
            Ok(None)
        }
        "failed" | "rejected" | "expired" => {
            let error = operation
                .get("error")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .unwrap_or(status);
            Err(error.to_string())
        }
        other => Err(format!("unexpected operation status {other}")),
    }
}

async fn state_models(client: &reqwest::Client, port: u16) -> Result<Value, String> {
    let state = get_json(client, port, STATE_PATH).await?;
    Ok(state.get("models").cloned().unwrap_or(json!([])))
}

async fn engine_instances(client: &reqwest::Client, port: u16) -> Result<Value, String> {
    let payload = rpc(client, port, "engine_status", json!({})).await?;
    Ok(payload.get("instances").cloned().unwrap_or(json!([])))
}

fn loopback_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| format!("http client: {error}"))
}

fn loopback_url(port: u16, path: &str) -> String {
    format!("http://127.0.0.1:{port}{path}")
}

async fn get_json(client: &reqwest::Client, port: u16, path: &str) -> Result<Value, String> {
    let response = client
        .get(loopback_url(port, path))
        .send()
        .await
        .map_err(|error| error.to_string())?;
    read_json(response).await
}

async fn rpc(
    client: &reqwest::Client,
    port: u16,
    action: &str,
    body: Value,
) -> Result<Value, String> {
    let response = client
        .post(loopback_url(port, &format!("{ACTION_PREFIX}/{action}")))
        .json(&body)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    read_json(response).await
}

async fn read_json(response: reqwest::Response) -> Result<Value, String> {
    let status = response.status();
    let value = response.json::<Value>().await.unwrap_or(Value::Null);
    if status.is_success() {
        return Ok(value);
    }
    let message = value
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| value.get("error").and_then(Value::as_str))
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("HTTP {status}"));
    Err(message)
}

fn is_busy(error: &str) -> bool {
    error.to_ascii_lowercase().contains("busy")
        || error.to_ascii_lowercase().contains("resource_busy")
}

async fn wait_until<T, F, Fut>(limit: Duration, timeout: &str, mut poll: F) -> Result<T, String>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Option<T>>,
{
    let deadline = Instant::now() + limit;
    loop {
        if let Some(value) = poll().await {
            return Ok(value);
        }
        if Instant::now() >= deadline {
            return Err(timeout.to_string());
        }
        tokio::time::sleep(POLL).await;
    }
}

fn catalog_models(models: &Value) -> impl Iterator<Item = &Value> {
    models.as_array().into_iter().flatten()
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn catalog_model_id(models: &Value, catalog_id: &str) -> Option<String> {
    catalog_models(models).find_map(|model| {
        (model.get("catalog_id").and_then(Value::as_str) == Some(catalog_id))
            .then(|| {
                model
                    .get("id")
                    .or_else(|| model.get("model_id"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .flatten()
    })
}

fn model_matches_catalog(model: &Value, catalog_id: &str, kind: VoiceKind) -> bool {
    if model.get("catalog_id").and_then(Value::as_str) == Some(catalog_id) {
        return true;
    }
    let id = model
        .get("id")
        .or_else(|| model.get("model_id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if id == catalog_id || id.starts_with(&format!("{catalog_id}-")) {
        return true;
    }
    model.get("family").and_then(Value::as_str) == Some(kind.family())
        && model.get("engine").and_then(Value::as_str) == Some(kind.engine())
}

pub(crate) fn ready_catalog_model_id(
    models: &Value,
    catalog_id: &str,
    kind: VoiceKind,
) -> Option<String> {
    catalog_models(models).find_map(|model| {
        let ready = model.get("status").and_then(Value::as_str) == Some("ready");
        (ready && model_matches_catalog(model, catalog_id, kind))
            .then(|| {
                model
                    .get("id")
                    .or_else(|| model.get("model_id"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .flatten()
    })
}

fn matching_instance<'a>(
    instances: &'a Value,
    runtime_id: &str,
    model_id: &str,
) -> Option<&'a Value> {
    instances.as_array()?.iter().find(|item| {
        item.get("runtime_id").and_then(Value::as_str) == Some(runtime_id)
            && item
                .get("model_ids")
                .and_then(Value::as_array)
                .is_some_and(|ids| ids.iter().any(|id| id.as_str() == Some(model_id)))
    })
}

fn instance_ready(instances: &Value, runtime_id: &str, model_id: &str) -> bool {
    matching_instance(instances, runtime_id, model_id)
        .and_then(|item| item.get("status").and_then(Value::as_str))
        == Some("ready")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_prepared_when_work_ran() {
        let status = with_prepared(json!({"loaded": true, "ready": true}), true);
        assert_eq!(status["prepared"], true);
        let skipped = with_prepared(json!({"loaded": true}), false);
        assert_eq!(skipped["prepared"], false);
    }

    #[test]
    fn busy_status_is_not_ready() {
        assert!(status_loaded(&json!({"loaded": true})));
        assert!(status_loaded(&json!({"ready": true, "loaded": false})));
        assert!(!status_loaded(
            &json!({"busy": true, "loaded": false, "ready": false})
        ));
        assert!(status_busy(&json!({"busy": true})));
        assert!(!status_busy(&json!({"busy": false, "loaded": true})));
    }

    #[test]
    fn picks_ready_catalog_model() {
        let models = json!([
            {"id": "tts-1", "catalog_id": "mili-tts", "status": "ready"},
            {"id": "sv-1", "catalog_id": "sensevoice-small", "status": "downloading"}
        ]);
        assert_eq!(
            ready_catalog_model_id(&models, "mili-tts", VoiceKind::Tts).as_deref(),
            Some("tts-1")
        );
        assert_eq!(
            ready_catalog_model_id(&models, "sensevoice-small", VoiceKind::Asr),
            None
        );
        assert_eq!(
            catalog_model_id(&models, "sensevoice-small").as_deref(),
            Some("sv-1")
        );
    }

    #[test]
    fn picks_ready_asr_model_without_catalog_id() {
        let models = json!([{
            "id": "sensevoice-small-abc123",
            "engine": "onnxruntime",
            "family": "sensevoice",
            "status": "ready"
        }]);
        assert_eq!(
            ready_catalog_model_id(&models, "sensevoice-small", VoiceKind::Asr).as_deref(),
            Some("sensevoice-small-abc123")
        );
        let by_family = json!([{
            "id": "sv-custom",
            "engine": "onnxruntime",
            "family": "sensevoice",
            "status": "ready"
        }]);
        assert_eq!(
            ready_catalog_model_id(&by_family, "sensevoice-small", VoiceKind::Asr).as_deref(),
            Some("sv-custom")
        );
    }

    #[test]
    fn completed_operation_is_done() {
        let op = json!({
            "status": "completed",
            "result": {"model_id": "tts-1", "existing": true}
        });
        let done = operation_outcome(&op).unwrap().unwrap();
        assert_eq!(done["model_id"], "tts-1");
        assert!(operation_outcome(&json!({"status": "running"})).unwrap().is_none());
        assert!(operation_outcome(&json!({"status": "failed", "error": "boom"}))
            .unwrap_err()
            .contains("boom"));
    }

    #[test]
    fn matches_running_engine_instance() {
        let instances = json!([
            {
                "runtime_id": "host-mili-tts",
                "model_ids": ["tts-1"],
                "status": "ready"
            }
        ]);
        assert!(instance_ready(&instances, "host-mili-tts", "tts-1"));
        assert!(!instance_ready(&instances, "host-onnxruntime", "tts-1"));
    }
}
