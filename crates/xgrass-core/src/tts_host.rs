//! Host mili-tts engine: download GGUF voices, synthesize WAV, and expose
//! HTTP + host MCP for the built-in TTS app.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use async_trait::async_trait;
use serde_json::{json, Value};
use xgrass_app::{codes, AppError, AppKey, AppTtsHost, LibraryHostRequest};
use xgrass_harness::llm::ToolSchema;
use xgrass_harness::tool::{DynamicTools, Tool, ToolContext, ToolOutcome};
use xgrass_tts::{normalize_voice, Engine as TtsEngine, Speech};

use crate::db::Db;
use crate::events::ChatEvent;
use crate::settings::Settings;

const MAX_CLIPS: usize = 16;
const MAX_TEXT_CHARS: usize = 8_000;

struct Clip {
    wav: Vec<u8>,
    #[allow(dead_code)]
    voice: String,
    created: Instant,
}

/// Shared host TTS engine used by `/api/tts`, Local Models Speech, and MCP.
pub struct TtsHost {
    engine: tokio::sync::Mutex<TtsEngine>,
    clips: Mutex<HashMap<String, Clip>>,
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
            settings,
            db,
            events: events.into(),
        }
    }

    pub async fn status_value(&self) -> Value {
        let status = self.engine.lock().await.status();
        let voice = self.current_voice();
        json!({
            "engine": "mili-tts",
            "repo": xgrass_tts::HF_REPO,
            "voice": voice,
            "ready": status.ready,
            "loaded": status.loaded,
            "voices": status.voices,
            "files": status.files,
        })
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
        let status = self
            .engine
            .lock()
            .await
            .ensure()
            .await
            .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
        let voice = self.current_voice();
        Ok(json!({
            "engine": "mili-tts",
            "voice": voice,
            "ready": status.ready,
            "loaded": status.loaded,
            "voices": status.voices,
            "files": status.files,
        }))
    }

    pub async fn speak(&self, text: &str, voice: Option<&str>) -> Result<Speech, String> {
        let fallback = self.current_voice();
        let chosen = normalize_voice(voice.or(Some(fallback.as_str()))).to_string();
        let mut engine = self.engine.lock().await;
        if !engine.status().ready {
            return Err("tts models are not downloaded yet".into());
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
        let voice = body.get("voice").and_then(Value::as_str).map(str::to_string);
        let play = body
            .get("play")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if !self.engine.lock().await.status().ready {
            self.ensure().await?;
        }
        let speech = self
            .speak(text, voice.as_deref())
            .await
            .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
        let id = self.store_clip(&speech);
        if play {
            self.emit_play(&id, &speech);
        }
        Ok(json!({
            "id": id,
            "voice": speech.voice,
            "sampleRate": speech.sample_rate,
            "durationMs": speech.duration_ms,
            "wavBase64": base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &speech.wav),
        }))
    }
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
            "List on-device mili-tts voices and whether the GGUF models are downloaded.",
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
            "Download the on-device mili-tts GGUF trunk, yomi model, and voice adapters if they are missing.",
            json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
        let name = format!("mcp__{}__ensure", self.server);
        match self.tts_host.ensure().await {
            Ok(value) => ToolOutcome::success(
                serde_json::to_string_pretty(&value).unwrap_or_default(),
            ),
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
            "Show the Local Models speech page (voices, download, test). Display only.",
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
            Ok(_) => ToolOutcome::success("Local Models speech page opened"),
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
        assert_eq!(status["voice"], xgrass_tts::DEFAULT_VOICE);
    }
}
