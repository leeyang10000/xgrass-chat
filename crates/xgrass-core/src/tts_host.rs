//! Host mili-tts engine: load Local Models GGUF voices, synthesize WAV, and
//! expose HTTP + host MCP for the built-in TTS app.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use async_trait::async_trait;
use serde_json::{json, Value};
use xgrass_app::{codes, AppError, AppKey, AppTtsHost, LibraryHostRequest};
use xgrass_harness::llm::ToolSchema;
use xgrass_harness::tool::{DynamicTools, Tool, ToolContext, ToolOutcome};
use xgrass_tts::{
    normalize_voice, speech_from_pcm, Engine as TtsEngine, LoadPaths, PreparedUtterance, Speech,
    VOICES,
};

use crate::db::Db;
use crate::events::ChatEvent;
use crate::settings::Settings;
use crate::tts_playback::TtsPlayback;

const MAX_CLIPS: usize = 16;
const MAX_TEXT_CHARS: usize = 8_000;

struct Clip {
    wav: Vec<u8>,
    #[allow(dead_code)]
    voice: String,
    created: Instant,
}

struct StreamJob {
    utterance: PreparedUtterance,
    parts: Vec<Option<Vec<u8>>>,
    created: Instant,
}

/// Shared host TTS engine used by `/api/tts`, Local Models catalog start, and MCP.
pub struct TtsHost {
    engine: tokio::sync::Mutex<TtsEngine>,
    clips: Mutex<HashMap<String, Clip>>,
    streams: Mutex<HashMap<String, StreamJob>>,
    last_status: Mutex<Value>,
    playback: TtsPlayback,
    settings: Arc<std::sync::RwLock<Settings>>,
    db: Db,
    events: crate::events::ChatEventBus,
}

impl std::fmt::Debug for TtsHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TtsHost").finish_non_exhaustive()
    }
}

impl TtsHost {
    pub(crate) fn new(
        cache_dir: PathBuf,
        settings: Arc<std::sync::RwLock<Settings>>,
        db: Db,
        events: impl Into<crate::events::ChatEventBus>,
    ) -> Self {
        Self {
            engine: tokio::sync::Mutex::new(TtsEngine::new(cache_dir)),
            clips: Mutex::new(HashMap::new()),
            streams: Mutex::new(HashMap::new()),
            last_status: Mutex::new(json!({
                "engine": "mili-tts",
                "repo": xgrass_tts::HF_REPO,
                "ready": false,
                "loaded": false,
                "busy": false,
            })),
            playback: TtsPlayback::new(),
            settings,
            db,
            events: events.into(),
        }
    }

    pub async fn status_value(&self) -> Value {
        let voice = self.current_voice();
        match self.engine.try_lock() {
            Ok(engine) => {
                let status = engine.status();
                let value = json!({
                    "engine": "mili-tts",
                    "repo": xgrass_tts::HF_REPO,
                    "voice": voice,
                    "ready": status.ready,
                    "loaded": status.loaded,
                    "busy": false,
                    "modelId": status.model_id,
                    "voices": status.voices,
                    "files": status.files,
                });
                if let Ok(mut last) = self.last_status.lock() {
                    *last = value.clone();
                }
                value
            }
            Err(_) => {
                let mut value = self
                    .last_status
                    .lock()
                    .map(|last| last.clone())
                    .unwrap_or_else(|_| {
                        json!({
                            "engine": "mili-tts",
                            "repo": xgrass_tts::HF_REPO,
                            "ready": false,
                            "loaded": false,
                        })
                    });
                if let Some(object) = value.as_object_mut() {
                    object.insert("voice".into(), json!(voice));
                    object.insert("busy".into(), json!(true));
                }
                value
            }
        }
    }

    pub fn current_voice(&self) -> String {
        normalize_voice(
            self.settings
                .read()
                .expect("settings lock")
                .tts_voice
                .as_deref(),
        )
        .to_string()
    }

    pub fn set_voice(&self, voice: &str) -> Result<String, AppError> {
        let voice = normalize_voice(Some(voice)).to_string();
        {
            let mut settings = self.settings.write().expect("settings lock");
            settings.tts_voice = Some(voice.clone());
            Settings::save(&self.db, &settings).map_err(|error| {
                AppError::new(codes::SERVICE_FAILED, format!("save tts voice: {error}"))
            })?;
        }
        Ok(voice)
    }

    pub async fn ensure(&self) -> Result<Value, AppError> {
        let status = self.status_value().await;
        if status.get("loaded").and_then(Value::as_bool) == Some(true) {
            return Ok(status);
        }
        Err(AppError::new(
            codes::SERVICE_FAILED,
            "Start mili-tts in Local Models first",
        ))
    }

    pub async fn load(&self, data_dir: &Path, body: &Value) -> Result<Value, AppError> {
        let paths = parse_load_paths(data_dir, body)?;
        let model_id = paths.model_id.clone();
        {
            let mut engine = self.engine.lock().await;
            tokio::task::block_in_place(|| engine.load_from(paths))
                .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
            if let Ok(mut last) = self.last_status.lock() {
                let status = engine.status();
                *last = json!({
                    "engine": "mili-tts",
                    "repo": xgrass_tts::HF_REPO,
                    "ready": status.ready,
                    "loaded": status.loaded,
                    "busy": false,
                    "modelId": status.model_id,
                    "voices": status.voices,
                    "files": status.files,
                });
            }
        }
        Ok(json!({
            "modelId": model_id,
            "loaded": true,
        }))
    }

    pub async fn unload(&self, body: &Value) -> Result<Value, AppError> {
        let model_id = body
            .get("modelId")
            .or_else(|| body.get("model_id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let mut engine = self.engine.lock().await;
        let current = engine.status().model_id;
        let matches = match (model_id, current.as_deref()) {
            (None, _) => true,
            (Some(wanted), Some(loaded)) => wanted == loaded,
            (Some(_), None) => false,
        };
        if matches {
            engine.unload();
        }
        if let Ok(mut last) = self.last_status.lock() {
            let status = engine.status();
            *last = json!({
                "engine": "mili-tts",
                "repo": xgrass_tts::HF_REPO,
                "ready": status.ready,
                "loaded": status.loaded,
                "busy": false,
                "modelId": status.model_id,
                "voices": status.voices,
                "files": status.files,
            });
        }
        Ok(json!({
            "modelId": model_id,
            "unloaded": matches,
        }))
    }

    pub async fn speak(&self, text: &str, voice: Option<&str>) -> Result<Speech, String> {
        let fallback = self.current_voice();
        let chosen = normalize_voice(voice.or(Some(fallback.as_str()))).to_string();
        let engine = self.engine.lock().await;
        if !engine.status().loaded {
            return Err("Start mili-tts in Local Models first".into());
        }
        tokio::task::block_in_place(|| engine.speak(text, Some(&chosen)))
    }

    pub fn store_clip(&self, speech: &Speech) -> String {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let mut clips = self.clips.lock().expect("tts clips lock");
        if clips.len() >= MAX_CLIPS {
            if let Some(oldest) = clips
                .iter()
                .min_by_key(|(_, clip)| clip.created)
                .map(|(key, _)| key.clone())
            {
                clips.remove(&oldest);
            }
        }
        clips.insert(
            id.clone(),
            Clip {
                wav: speech.wav.clone(),
                voice: speech.voice.clone(),
                created: Instant::now(),
            },
        );
        id
    }

    pub fn clip_wav(&self, id: &str) -> Option<Vec<u8>> {
        self.clips
            .lock()
            .expect("tts clips lock")
            .get(id)
            .map(|clip| clip.wav.clone())
    }

    pub fn emit_play(&self, id: &str, speech: &Speech) {
        let _ = self.events.send(ChatEvent::TtsPlay {
            id: id.to_string(),
            voice: speech.voice.clone(),
            duration_ms: speech.duration_ms,
        });
    }

    pub fn stop_playback(&self) {
        self.playback.stop();
    }

    async fn dispatch(
        &self,
        _app_key: &str,
        request: LibraryHostRequest,
    ) -> Result<Value, AppError> {
        let raw_path = request.path.as_str();
        let (method, rest) = match raw_path.split_once(' ') {
            Some((method, rest)) => (method.trim(), rest.trim()),
            None => ("GET", raw_path.trim()),
        };
        let rest = rest.trim_start_matches('/');
        let segments: Vec<&str> = rest
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect();
        match (method, segments.as_slice()) {
            ("GET" | "HEAD", []) => Ok(self.status_value().await),
            ("POST", ["ensure"]) => self.ensure().await,
            ("POST", ["voice"]) => {
                let voice = request
                    .body
                    .get("voice")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AppError::new(codes::INVALID_ARGUMENTS, "voice is required"))?;
                let voice = self.set_voice(voice)?;
                Ok(json!({ "voice": voice }))
            }
            ("POST", ["speak"]) => self.speak_json(request.body).await,
            ("POST", ["speak", "next"]) => self.speak_next_json(request.body).await,
            ("POST", ["stop"]) => {
                self.stop_playback();
                Ok(json!({ "stopped": true }))
            }
            ("GET" | "HEAD", ["clips", id]) => {
                let wav = self.clip_wav(id).ok_or_else(|| {
                    AppError::new(codes::NOT_FOUND, format!("tts clip not found: {id}"))
                })?;
                Ok(json!({
                    "id": id,
                    "wavBase64": base64::Engine::encode(&base64::engine::general_purpose::STANDARD, wav),
                }))
            }
            _ => Err(AppError::new(codes::NOT_FOUND, "tts route not found")),
        }
    }

    pub(crate) async fn speak_json(&self, body: Value) -> Result<Value, AppError> {
        let text = body
            .get("text")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| AppError::new(codes::INVALID_ARGUMENTS, "text is required"))?;
        if text.chars().count() > MAX_TEXT_CHARS {
            return Err(AppError::new(
                codes::INVALID_ARGUMENTS,
                format!("text exceeds {MAX_TEXT_CHARS} characters"),
            ));
        }
        let voice = body
            .get("voice")
            .and_then(Value::as_str)
            .map(str::to_string);
        let play = body.get("play").and_then(Value::as_bool).unwrap_or(true);
        let stream = body.get("stream").and_then(Value::as_bool).unwrap_or(false);
        if !self.engine.lock().await.status().loaded {
            return Err(AppError::new(
                codes::SERVICE_FAILED,
                "Start mili-tts in Local Models first",
            ));
        }
        if stream && !play {
            return self.speak_stream(text, voice.as_deref()).await;
        }
        let speech = self
            .speak(text, voice.as_deref())
            .await
            .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
        let id = self.store_clip(&speech);
        if play {
            self.playback
                .play_wav(&speech.wav)
                .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
            self.emit_play(&id, &speech);
        }
        Ok(speech_json(&id, &speech, 0, 1, false))
    }

    async fn speak_stream(&self, text: &str, voice: Option<&str>) -> Result<Value, AppError> {
        let fallback = self.current_voice();
        let chosen = normalize_voice(voice.or(Some(fallback.as_str()))).to_string();
        let engine = self.engine.lock().await;
        let (utterance, first) = tokio::task::block_in_place(|| -> Result<_, String> {
            let utterance = engine.prepare(text, Some(&chosen))?;
            let pcm = engine.synthesize_prepared(&utterance, 0)?;
            let speech = speech_from_pcm(&pcm, utterance.sample_rate, utterance.voice.clone());
            Ok((utterance, speech))
        })
        .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
        drop(engine);
        let parts = utterance.sentence_count();
        let id = self.store_clip(&first);
        self.store_stream(id.clone(), utterance, first.wav.clone());
        Ok(speech_json(&id, &first, 0, parts, parts > 1))
    }

    pub(crate) async fn speak_next_json(&self, body: Value) -> Result<Value, AppError> {
        let id = body
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| AppError::new(codes::INVALID_ARGUMENTS, "id is required"))?;
        let (index, utterance) = {
            let streams = self.streams.lock().expect("tts streams lock");
            let job = streams.get(id).ok_or_else(|| {
                AppError::new(codes::NOT_FOUND, format!("tts stream not found: {id}"))
            })?;
            let Some(index) = job.parts.iter().position(|part| part.is_none()) else {
                return Ok(json!({
                    "id": id,
                    "done": true,
                    "hasMore": false,
                }));
            };
            (index, job.utterance.clone())
        };
        let engine = self.engine.lock().await;
        let speech = tokio::task::block_in_place(|| -> Result<Speech, String> {
            let pcm = engine.synthesize_prepared(&utterance, index)?;
            Ok(speech_from_pcm(
                &pcm,
                utterance.sample_rate,
                utterance.voice.clone(),
            ))
        })
        .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
        drop(engine);
        {
            let mut streams = self.streams.lock().expect("tts streams lock");
            if let Some(job) = streams.get_mut(id) {
                if index < job.parts.len() {
                    job.parts[index] = Some(speech.wav.clone());
                }
            }
        }
        let parts = utterance.sentence_count();
        Ok(speech_json(id, &speech, index, parts, index + 1 < parts))
    }

    fn store_stream(&self, id: String, utterance: PreparedUtterance, first_wav: Vec<u8>) {
        let mut parts = vec![None; utterance.sentence_count().max(1)];
        if let Some(slot) = parts.get_mut(0) {
            *slot = Some(first_wav);
        }
        let mut streams = self.streams.lock().expect("tts streams lock");
        evict_oldest(&mut streams, MAX_CLIPS);
        streams.insert(
            id,
            StreamJob {
                utterance,
                parts,
                created: Instant::now(),
            },
        );
    }
}

fn speech_json(id: &str, speech: &Speech, index: usize, parts: usize, has_more: bool) -> Value {
    json!({
        "id": id,
        "voice": speech.voice,
        "sampleRate": speech.sample_rate,
        "durationMs": speech.duration_ms,
        "index": index,
        "parts": parts,
        "hasMore": has_more,
        "wavBase64": base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            &speech.wav,
        ),
    })
}

fn evict_oldest<T>(map: &mut HashMap<String, T>, max: usize)
where
    T: StreamAge,
{
    while map.len() >= max {
        let oldest = map
            .iter()
            .min_by_key(|(_, item)| item.created())
            .map(|(key, _)| key.clone());
        if let Some(key) = oldest {
            map.remove(&key);
        } else {
            break;
        }
    }
}

trait StreamAge {
    fn created(&self) -> Instant;
}

impl StreamAge for StreamJob {
    fn created(&self) -> Instant {
        self.created
    }
}

fn parse_load_paths(data_dir: &Path, body: &Value) -> Result<LoadPaths, AppError> {
    let model_id = body
        .get("modelId")
        .or_else(|| body.get("model_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::new(codes::INVALID_ARGUMENTS, "modelId is required"))?;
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
    let mut voices = HashMap::new();
    for voice in VOICES {
        voices.insert(voice.id.to_string(), required(voice.id)?);
    }
    Ok(LoadPaths {
        model_id: model_id.to_string(),
        trunk: required("trunk")?,
        yomi: required("yomi")?,
        voices,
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

impl AppTtsHost for TtsHost {
    fn handle<'a>(
        &'a self,
        app_key: &'a str,
        request: LibraryHostRequest,
    ) -> Pin<Box<dyn Future<Output = Result<Value, AppError>> + Send + 'a>> {
        Box::pin(self.dispatch(app_key, request))
    }
}

pub(crate) struct TtsMcpProvider {
    pub(crate) manager: Arc<xgrass_app::AppManager>,
    pub(crate) app_key: AppKey,
    pub(crate) server: String,
    pub(crate) tts_host: Arc<TtsHost>,
    pub(crate) events: crate::events::ChatEventBus,
}

impl TtsMcpProvider {
    pub(crate) fn tool_names(&self) -> Vec<String> {
        vec![
            format!("mcp__{}__voices", self.server),
            format!("mcp__{}__ensure", self.server),
            format!("mcp__{}__speak", self.server),
            format!("mcp__{}__focus", self.server),
        ]
    }
}

impl DynamicTools for TtsMcpProvider {
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        vec![
            Arc::new(TtsVoicesTool {
                server: self.server.clone(),
                tts_host: self.tts_host.clone(),
            }),
            Arc::new(TtsEnsureTool {
                server: self.server.clone(),
                tts_host: self.tts_host.clone(),
            }),
            Arc::new(TtsSpeakTool {
                server: self.server.clone(),
                tts_host: self.tts_host.clone(),
            }),
            Arc::new(TtsFocusTool {
                manager: self.manager.clone(),
                app_key: self.app_key.clone(),
                server: self.server.clone(),
                events: self.events.clone(),
            }),
        ]
    }
}

struct TtsVoicesTool {
    server: String,
    tts_host: Arc<TtsHost>,
}

#[async_trait]
impl Tool for TtsVoicesTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            format!("mcp__{}__voices", self.server),
            "List on-device mili-tts voices and whether the catalog model is loaded in the host.",
            json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
        ToolOutcome::success(
            serde_json::to_string_pretty(&self.tts_host.status_value().await).unwrap_or_default(),
        )
    }
}

struct TtsEnsureTool {
    server: String,
    tts_host: Arc<TtsHost>,
}

#[async_trait]
impl Tool for TtsEnsureTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            format!("mcp__{}__ensure", self.server),
            "Return host mili-tts status. Does not download weights. Download kevinzhow/mili-tts in Local Models and start it with the built-in runtime first.",
            json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
        let name = format!("mcp__{}__ensure", self.server);
        match self.tts_host.ensure().await {
            Ok(value) => {
                ToolOutcome::success(serde_json::to_string_pretty(&value).unwrap_or_default())
            }
            Err(error) => ToolOutcome::failure(&name, error.code, error.message),
        }
    }
}

struct TtsSpeakTool {
    server: String,
    tts_host: Arc<TtsHost>,
}

#[async_trait]
impl Tool for TtsSpeakTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            format!("mcp__{}__speak", self.server),
            "Speak text with the on-device mili-tts engine. Plays on the host and returns duration. Voices: suqing, linxi, luchuan.",
            json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "Text to speak (Chinese and/or English)." },
                    "voice": { "type": "string", "description": "suqing (default), linxi, or luchuan." }
                },
                "required": ["text"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let name = format!("mcp__{}__speak", self.server);
        match self.tts_host.speak_json(args).await {
            Ok(value) => {
                let mut slim = value;
                if let Some(object) = slim.as_object_mut() {
                    object.remove("wavBase64");
                }
                ToolOutcome::success(serde_json::to_string_pretty(&slim).unwrap_or_default())
            }
            Err(error) => ToolOutcome::failure(&name, error.code, error.message),
        }
    }
}

struct TtsFocusTool {
    manager: Arc<xgrass_app::AppManager>,
    app_key: AppKey,
    server: String,
    events: crate::events::ChatEventBus,
}

#[async_trait]
impl Tool for TtsFocusTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            format!("mcp__{}__focus", self.server),
            "Show Local Models so the user can download and start mili-tts like other models. Display only.",
            json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
        let name = format!("mcp__{}__focus", self.server);
        match crate::apps::show_running_app_record(
            &self.manager,
            &self.events,
            &self.app_key,
            Some("worker"),
        ) {
            Ok(_) => ToolOutcome::success("Local Models opened"),
            Err(error) => ToolOutcome::failure(&name, error.code, error.message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[tokio::test]
    async fn status_reports_missing_models_without_download() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("xgrass.db")).unwrap();
        let settings = Arc::new(std::sync::RwLock::new(Settings::default()));
        let (events, _) = crate::events::ChatEventBus::channel(8);
        let host = TtsHost::new(dir.path().join("tts"), settings, db, events);
        let status = host.status_value().await;
        assert_eq!(status["engine"], "mili-tts");
        assert_eq!(status["ready"], false);
        assert_eq!(status["busy"], false);
        assert_eq!(status["voice"], xgrass_tts::DEFAULT_VOICE);
    }

    #[tokio::test]
    async fn status_reports_busy_without_waiting_on_the_engine_lock() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("xgrass.db")).unwrap();
        let settings = Arc::new(std::sync::RwLock::new(Settings::default()));
        let (events, _) = crate::events::ChatEventBus::channel(8);
        let host = TtsHost::new(dir.path().join("tts"), settings, db, events);
        let _guard = host.engine.lock().await;
        let status = host.status_value().await;
        assert_eq!(status["busy"], true);
        assert_eq!(status["loaded"], false);
        assert_eq!(status["ready"], false);
    }

    #[tokio::test]
    async fn busy_status_keeps_last_loaded_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("xgrass.db")).unwrap();
        let settings = Arc::new(std::sync::RwLock::new(Settings::default()));
        let (events, _) = crate::events::ChatEventBus::channel(8);
        let host = TtsHost::new(dir.path().join("tts"), settings, db, events);
        *host.last_status.lock().unwrap() = json!({
            "engine": "mili-tts",
            "ready": true,
            "loaded": true,
            "busy": false,
            "modelId": "mili-1",
        });
        let _guard = host.engine.lock().await;
        let status = host.status_value().await;
        assert_eq!(status["busy"], true);
        assert_eq!(status["loaded"], true);
        assert_eq!(status["ready"], true);
        assert_eq!(status["modelId"], "mili-1");
    }

    #[test]
    fn set_voice_persists_normalized_id() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("xgrass.db")).unwrap();
        let settings = Arc::new(std::sync::RwLock::new(Settings::default()));
        let (events, _) = crate::events::ChatEventBus::channel(8);
        let host = TtsHost::new(dir.path().join("tts"), settings, db, events);
        assert_eq!(host.set_voice("linxi").unwrap(), "linxi");
        assert_eq!(host.current_voice(), "linxi");
        assert_eq!(host.set_voice("nope").unwrap(), xgrass_tts::DEFAULT_VOICE);
        assert_eq!(host.current_voice(), xgrass_tts::DEFAULT_VOICE);
    }

    #[tokio::test]
    async fn speak_next_without_a_stream_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("xgrass.db")).unwrap();
        let settings = Arc::new(std::sync::RwLock::new(Settings::default()));
        let (events, _) = crate::events::ChatEventBus::channel(8);
        let host = TtsHost::new(dir.path().join("tts"), settings, db, events);
        let error = host
            .speak_next_json(json!({ "id": "missing" }))
            .await
            .unwrap_err();
        assert_eq!(error.code, codes::NOT_FOUND);
    }
}
