//! Host ONNX Runtime: load/unload Local Models graphs and transcribe audio.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Value};
use xgrass_app::{codes, AppError};
use xgrass_onnx::{Engine, Family, LoadSpec, Mode};

fn idle_onnx_status() -> Value {
    json!({
        "engine": "onnxruntime",
        "ready": false,
        "loaded": false,
        "busy": false,
        "modelId": Value::Null,
        "family": Value::Null,
        "backend": xgrass_onnx::preferred_backend(),
        "vad": false,
    })
}

fn onnx_status_json(status: &xgrass_onnx::Status) -> Value {
    json!({
        "engine": "onnxruntime",
        "ready": status.ready,
        "loaded": status.loaded,
        "busy": false,
        "modelId": status.model_id,
        "family": status.family,
        "backend": status.backend,
        "vad": status.vad,
        "sessions": status.sessions,
    })
}

fn with_busy(mut status: Value) -> Value {
    if let Some(object) = status.as_object_mut() {
        object.insert("busy".into(), json!(true));
    }
    status
}

/// Shared ONNX session pool used by Host API and `/api/asr`.
pub struct OnnxHost {
    engine: tokio::sync::Mutex<Engine>,
    last_status: Mutex<Value>,
}

impl std::fmt::Debug for OnnxHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnnxHost").finish_non_exhaustive()
    }
}

impl OnnxHost {
    pub fn new() -> Self {
        Self {
            engine: tokio::sync::Mutex::new(Engine::new()),
            last_status: Mutex::new(idle_onnx_status()),
        }
    }

    pub async fn status_value(&self) -> Value {
        match self.engine.try_lock() {
            Ok(engine) => {
                let status = onnx_status_json(&engine.status());
                if let Ok(mut last) = self.last_status.lock() {
                    *last = status.clone();
                }
                status
            }
            Err(_) => with_busy(
                self.last_status
                    .lock()
                    .map(|last| last.clone())
                    .unwrap_or_else(|_| idle_onnx_status()),
            ),
        }
    }

    pub async fn load(&self, data_dir: &Path, body: &Value) -> Result<Value, AppError> {
        let spec = parse_load_spec(data_dir, body)?;
        let info = {
            let mut engine = self.engine.lock().await;
            let info = tokio::task::block_in_place(|| engine.load(spec))
                .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
            if let Ok(mut last) = self.last_status.lock() {
                *last = onnx_status_json(&engine.status());
            }
            info
        };
        Ok(json!({
            "modelId": info.model_id,
            "family": info.family,
            "mode": info.mode,
            "loaded": true,
        }))
    }

    pub async fn unload(&self, body: &Value) -> Result<Value, AppError> {
        let model_id = body
            .get("modelId")
            .or_else(|| body.get("model_id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| AppError::new(codes::INVALID_ARGUMENTS, "modelId is required"))?;
        let removed = {
            let mut engine = self.engine.lock().await;
            let removed = engine.unload(model_id);
            if let Ok(mut last) = self.last_status.lock() {
                *last = onnx_status_json(&engine.status());
            }
            removed
        };
        Ok(json!({ "modelId": model_id, "unloaded": removed }))
    }

    pub async fn transcribe(&self, body: &Value) -> Result<Value, AppError> {
        let wav = optional_bytes(body, "wavBase64")?;
        let pcm = optional_pcm(body)?;
        let sample_rate = body
            .get("sampleRate")
            .or_else(|| body.get("sample_rate"))
            .and_then(Value::as_u64)
            .map(|value| value as u32);
        let language = body.get("language").and_then(Value::as_str);
        let text_norm = body
            .get("textNorm")
            .or_else(|| body.get("text_norm"))
            .and_then(Value::as_str);
        let model_id = body
            .get("modelId")
            .or_else(|| body.get("model_id"))
            .and_then(Value::as_str);
        let engine = self.engine.lock().await;
        let result = tokio::task::block_in_place(|| {
            engine.transcribe(
                wav.as_deref(),
                pcm.as_deref(),
                sample_rate,
                language,
                text_norm,
                model_id,
            )
        })
        .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
        Ok(json!({
            "text": result.text,
            "language": result.language,
            "durationMs": result.duration_ms,
        }))
    }

    pub async fn stream(&self, body: &Value) -> Result<Value, AppError> {
        let wav = optional_bytes(body, "wavBase64")?;
        let pcm = optional_pcm(body)?;
        let sample_rate = body
            .get("sampleRate")
            .or_else(|| body.get("sample_rate"))
            .and_then(Value::as_u64)
            .map(|value| value as u32);
        let language = body.get("language").and_then(Value::as_str);
        let text_norm = body
            .get("textNorm")
            .or_else(|| body.get("text_norm"))
            .and_then(Value::as_str);
        let model_id = body
            .get("modelId")
            .or_else(|| body.get("model_id"))
            .and_then(Value::as_str);
        let reset = body.get("reset").and_then(Value::as_bool).unwrap_or(false);
        let flush = body.get("flush").and_then(Value::as_bool).unwrap_or(false);
        let mut engine = self.engine.lock().await;
        let result = tokio::task::block_in_place(|| {
            engine.stream_push(
                wav.as_deref(),
                pcm.as_deref(),
                sample_rate,
                language,
                text_norm,
                model_id,
                reset,
                flush,
            )
        })
        .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
        Ok(json!({
            "utterances": result.utterances,
            "partial": result.partial,
            "speaking": result.speaking,
            "language": result.language,
        }))
    }
}

impl Default for OnnxHost {
    fn default() -> Self {
        Self::new()
    }
}

fn parse_load_spec(data_dir: &Path, body: &Value) -> Result<LoadSpec, AppError> {
    let model_id = body
        .get("modelId")
        .or_else(|| body.get("model_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::new(codes::INVALID_ARGUMENTS, "modelId is required"))?;
    let family = Family::parse(
        body.get("family")
            .and_then(Value::as_str)
            .unwrap_or(xgrass_onnx::SENSEVOICE_FAMILY),
    )
    .map_err(|error| AppError::new(codes::INVALID_ARGUMENTS, error))?;
    let mode = Mode::parse(
        body.get("mode")
            .and_then(Value::as_str)
            .unwrap_or(xgrass_onnx::ASR_MODE),
    )
    .map_err(|error| AppError::new(codes::INVALID_ARGUMENTS, error))?;
    let files = body
        .get("files")
        .and_then(Value::as_object)
        .ok_or_else(|| AppError::new(codes::INVALID_ARGUMENTS, "files is required"))?;
    let required = |key: &str| -> Result<PathBuf, AppError> {
        let raw = files
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                AppError::new(codes::INVALID_ARGUMENTS, format!("files.{key} is required"))
            })?;
        resolve_under(data_dir, raw)
    };
    let optional = |key: &str| -> Result<Option<PathBuf>, AppError> {
        match files.get(key).and_then(Value::as_str).map(str::trim) {
            Some(raw) if !raw.is_empty() => resolve_under(data_dir, raw).map(Some),
            _ => Ok(None),
        }
    };
    Ok(LoadSpec {
        model_id: model_id.to_string(),
        family,
        mode,
        main: required("main")?,
        tokens: required("tokens")?,
        cmvn: required("cmvn")?,
        vad: required("vad")?,
        config: optional("config")?,
        bpe: optional("bpe")?,
    })
}

fn resolve_under(root: &Path, raw: &str) -> Result<PathBuf, AppError> {
    let candidate = PathBuf::from(raw);
    if raw.split(['/', '\\']).any(|part| part == "..") {
        return Err(AppError::new(
            codes::PATH_ESCAPE,
            "model file path is outside the Local Models data directory",
        ));
    }
    let root = root.canonicalize().map_err(|error| {
        AppError::new(
            codes::NOT_FOUND,
            format!("Local Models data directory is unavailable: {error}"),
        )
    })?;
    let joined = if candidate.is_absolute() {
        candidate
    } else {
        root.join(candidate)
    };
    let canonical = joined.canonicalize().map_err(|error| {
        AppError::new(codes::NOT_FOUND, format!("model file is missing: {error}"))
    })?;
    if !canonical.starts_with(&root) {
        return Err(AppError::new(
            codes::PATH_ESCAPE,
            "model file path is outside the Local Models data directory",
        ));
    }
    Ok(canonical)
}

fn optional_bytes(body: &Value, field: &str) -> Result<Option<Vec<u8>>, AppError> {
    let Some(raw) = body.get(field).and_then(Value::as_str) else {
        return Ok(None);
    };
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    base64::Engine::decode(&base64::engine::general_purpose::STANDARD, raw)
        .map(Some)
        .map_err(|_| {
            AppError::new(
                codes::INVALID_ARGUMENTS,
                format!("{field} is not valid base64"),
            )
        })
}

fn optional_pcm(body: &Value) -> Result<Option<Vec<f32>>, AppError> {
    let Some(bytes) = optional_bytes(body, "pcmBase64")? else {
        return Ok(None);
    };
    if bytes.len() % 4 != 0 {
        return Err(AppError::new(
            codes::INVALID_ARGUMENTS,
            "pcmBase64 must be little-endian f32 samples",
        ));
    }
    let mut samples = Vec::with_capacity(bytes.len() / 4);
    for chunk in bytes.chunks_exact(4) {
        samples.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Ok(Some(samples))
}

#[cfg(test)]
mod tests {
    use super::{resolve_under, OnnxHost};
    use serde_json::json;
    use std::fs;

    #[test]
    fn reject_parent_segments_and_escape() {
        let root = tempfile::tempdir().unwrap();
        let allowed = root.path().join("models/m1/files");
        fs::create_dir_all(&allowed).unwrap();
        let ok = allowed.join("model_quant.onnx");
        fs::write(&ok, b"onnx").unwrap();
        assert!(resolve_under(root.path(), ok.to_str().unwrap()).is_ok());
        assert!(resolve_under(root.path(), "models/m1/files/../files/model_quant.onnx").is_err());
        let outside = tempfile::tempdir().unwrap();
        let other = outside.path().join("secret.onnx");
        fs::write(&other, b"nope").unwrap();
        let err = resolve_under(root.path(), other.to_str().unwrap()).unwrap_err();
        assert_eq!(err.code, xgrass_app::codes::PATH_ESCAPE);
    }

    #[tokio::test]
    async fn status_reports_busy_without_waiting_on_the_engine_lock() {
        let host = OnnxHost::new();
        let _guard = host.engine.lock().await;
        let status = host.status_value().await;
        assert_eq!(status["busy"], true);
        assert_eq!(status["loaded"], false);
        assert_eq!(status["ready"], false);
    }

    #[tokio::test]
    async fn busy_status_keeps_last_loaded_snapshot() {
        let host = OnnxHost::new();
        *host.last_status.lock().unwrap() = json!({
            "engine": "onnxruntime",
            "ready": true,
            "loaded": true,
            "busy": false,
            "modelId": "sv-1",
        });
        let _guard = host.engine.lock().await;
        let status = host.status_value().await;
        assert_eq!(status["busy"], true);
        assert_eq!(status["loaded"], true);
        assert_eq!(status["ready"], true);
        assert_eq!(status["modelId"], "sv-1");
    }
}
