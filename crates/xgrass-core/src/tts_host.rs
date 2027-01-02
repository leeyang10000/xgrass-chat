//! Host TTS engines: mili-tts GGUF plus 芝麻 / 绿豆 WASM, all running in the
//! harness sidecar. Expose HTTP + host MCP for the Local Models app.

use std::collections::{HashMap, HashSet};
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
use xgrass_tts::bean::{self, Kind as BeanKind};
use xgrass_tts::{
    normalize_voice, speech_from_pcm, voice_by_id, Engine as TtsEngine, LoadPaths,
    Mix, PreparedUtterance, Speech, DEFAULT_VOICE, HF_REPO, VOICES,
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
    parts: Vec<Option<Speech>>,
    cursor: usize,
    inflight: HashSet<usize>,
    error: Option<String>,
    created: Instant,
}

struct TtsSlot {
    cache: PathBuf,
    mili: TtsEngine,
    zhima: Option<bean::Engine>,
    lvdou: Option<bean::Engine>,
    last_active: &'static str,
}

impl TtsSlot {
    fn new(cache: PathBuf) -> Self {
        Self {
            mili: TtsEngine::new(cache.clone()),
            cache,
            zhima: None,
            lvdou: None,
            last_active: "mili-tts",
        }
    }

    fn engine_id(&self) -> &'static str {
        if self.engine_loaded(self.last_active) {
            return self.last_active;
        }
        self.first_loaded().unwrap_or("mili-tts")
    }

    fn first_loaded(&self) -> Option<&'static str> {
        ["mili-tts", "zhima-tts", "lvdou-tts"]
            .into_iter()
            .find(|id| self.engine_loaded(id))
    }

    fn engine_loaded(&self, id: &str) -> bool {
        match id {
            "mili-tts" => self.mili.status().loaded,
            "zhima-tts" => self.zhima.as_ref().is_some_and(|engine| engine.status().loaded),
            "lvdou-tts" => self.lvdou.as_ref().is_some_and(|engine| engine.status().loaded),
            _ => false,
        }
    }

    fn loaded(&self) -> bool {
        self.first_loaded().is_some()
    }

    fn model_id_for(&self, engine: &str) -> Option<String> {
        match engine {
            "mili-tts" => self.mili.status().model_id,
            "zhima-tts" => self.zhima.as_ref().and_then(|item| item.status().model_id),
            "lvdou-tts" => self.lvdou.as_ref().and_then(|item| item.status().model_id),
            _ => None,
        }
    }

    fn voices(&self) -> Vec<xgrass_tts::VoiceStatus> {
        let mut out = Vec::new();
        if self.engine_loaded("mili-tts") {
            out.extend(self.mili.status().voices);
        }
        if let Some(engine) = &self.zhima {
            if engine.status().loaded {
                out.extend(engine.status().voices);
            }
        }
        if let Some(engine) = &self.lvdou {
            if engine.status().loaded {
                out.extend(engine.status().voices);
            }
        }
        if out.is_empty() {
            out = self.mili.status().voices;
        }
        out
    }

    fn engine_entries(&self) -> Vec<Value> {
        let mut out = Vec::new();
        for id in ["mili-tts", "zhima-tts", "lvdou-tts"] {
            if !self.engine_loaded(id) {
                continue;
            }
            let (voices, files) = match id {
                "mili-tts" => {
                    let status = self.mili.status();
                    (json!(status.voices), json!(status.files))
                }
                "zhima-tts" => {
                    let status = self.zhima.as_ref().unwrap().status();
                    (json!(status.voices), json!(status.files))
                }
                _ => {
                    let status = self.lvdou.as_ref().unwrap().status();
                    (json!(status.voices), json!(status.files))
                }
            };
            out.push(json!({
                "engine": id,
                "repo": repo_for(id),
                "loaded": true,
                "ready": true,
                "modelId": self.model_id_for(id),
                "voices": voices,
                "files": files,
            }));
        }
        out
    }

    fn load_mili(&mut self, paths: LoadPaths) -> Result<(), String> {
        self.mili.load_from(paths)?;
        self.last_active = "mili-tts";
        Ok(())
    }

    fn load_bean(&mut self, paths: bean::LoadPaths) -> Result<(), String> {
        let kind = paths.kind;
        let mut engine = bean::Engine::new(kind);
        engine.load_from(paths)?;
        match kind {
            BeanKind::Zhima => {
                self.zhima = Some(engine);
                self.last_active = "zhima-tts";
            }
            BeanKind::Lvdou => {
                self.lvdou = Some(engine);
                self.last_active = "lvdou-tts";
            }
        }
        Ok(())
    }

    fn unload(&mut self, model_id: Option<&str>) -> bool {
        match model_id {
            None => {
                let any = self.loaded();
                self.mili.unload();
                self.zhima = None;
                self.lvdou = None;
                self.last_active = "mili-tts";
                any
            }
            Some(wanted) => {
                let mut matched = false;
                if self.mili.status().model_id.as_deref() == Some(wanted) {
                    self.mili.unload();
                    matched = true;
                }
                if self.zhima.as_ref().and_then(|item| item.status().model_id).as_deref() == Some(wanted)
                {
                    self.zhima = None;
                    matched = true;
                }
                if self.lvdou.as_ref().and_then(|item| item.status().model_id).as_deref() == Some(wanted)
                {
                    self.lvdou = None;
                    matched = true;
                }
                if !self.engine_loaded(self.last_active) {
                    self.last_active = self.first_loaded().unwrap_or("mili-tts");
                }
                matched
            }
        }
    }

    fn resolve_target(&self, voice: Option<&str>, stored: Option<&str>) -> Result<(&'static str, String), String> {
        let requested = persist_voice(voice.or(stored).unwrap_or(""));
        let preferred = engine_for_voice(requested);
        if self.engine_loaded(preferred) {
            return Ok((preferred, normalize_for(preferred, Some(requested)).to_string()));
        }
        let fallback = self
            .first_loaded()
            .ok_or_else(|| "Start a TTS model in Local Models first".to_string())?;
        Ok((fallback, normalize_for(fallback, Some(requested)).to_string()))
    }

    fn speak(
        &mut self,
        text: &str,
        engine: &str,
        voice: &str,
        mix: Option<&Mix>,
    ) -> Result<Speech, String> {
        self.last_active = match engine {
            "zhima-tts" => "zhima-tts",
            "lvdou-tts" => "lvdou-tts",
            _ => "mili-tts",
        };
        match engine {
            "zhima-tts" => self
                .zhima
                .as_mut()
                .ok_or_else(|| "Start zhima-tts in Local Models first".to_string())?
                .speak_with(text, Some(voice), mix),
            "lvdou-tts" => self
                .lvdou
                .as_mut()
                .ok_or_else(|| "Start lvdou-tts in Local Models first".to_string())?
                .speak_with(text, Some(voice), mix),
            _ => self.mili.speak_with(text, Some(voice), mix),
        }
    }

    fn prepare(
        &self,
        text: &str,
        voice: Option<&str>,
    ) -> Result<PreparedUtterance, String> {
        self.mili.prepare(text, voice)
    }

    fn synthesize_prepared(
        &self,
        utterance: &PreparedUtterance,
        index: usize,
    ) -> Result<Vec<f32>, String> {
        self.mili.synthesize_prepared(utterance, index)
    }
}

/// Shared host TTS engine used by `/api/tts`, Local Models catalog start, and MCP.
pub struct TtsHost {
    engine: Arc<tokio::sync::Mutex<TtsSlot>>,
    clips: Mutex<HashMap<String, Clip>>,
    streams: Arc<Mutex<HashMap<String, StreamJob>>>,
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
            engine: Arc::new(tokio::sync::Mutex::new(TtsSlot::new(cache_dir))),
            clips: Mutex::new(HashMap::new()),
            streams: Arc::new(Mutex::new(HashMap::new())),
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
        let mix = self.current_mix();
        match self.engine.try_lock() {
            Ok(engine) => {
                let voice = self.current_voice();
                let mut value = status_json(&engine, &voice, false);
                attach_mix(&mut value, &mix);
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
                            "repo": HF_REPO,
                            "ready": false,
                            "loaded": false,
                        })
                    });
                let voice = self.current_voice();
                if let Some(object) = value.as_object_mut() {
                    object.insert("voice".into(), json!(voice));
                    object.insert("busy".into(), json!(true));
                }
                attach_mix(&mut value, &mix);
                value
            }
        }
    }

    pub fn current_voice(&self) -> String {
        persist_voice(
            self.settings
                .read()
                .expect("settings lock")
                .tts_voice
                .as_deref()
                .unwrap_or(""),
        )
        .to_string()
    }

    pub fn current_mix(&self) -> Mix {
        let settings = self.settings.read().expect("settings lock");
        Mix::parse(settings.tts_mix.as_deref())
            .unwrap_or_else(|| bean::mix_for_voice(&self.current_voice_locked(&settings)))
    }

    fn current_voice_locked(&self, settings: &Settings) -> String {
        persist_voice(settings.tts_voice.as_deref().unwrap_or("")).to_string()
    }

    pub fn set_voice(&self, voice: &str) -> Result<String, AppError> {
        self.set_voice_config(voice, None).map(|value| value.0)
    }

    pub fn set_voice_config(
        &self,
        voice: &str,
        mix: Option<&Value>,
    ) -> Result<(String, Mix), AppError> {
        let voice = persist_voice(voice).to_string();
        let mix = mix
            .map(Mix::from_json)
            .unwrap_or_else(|| self.current_mix());
        {
            let mut settings = self.settings.write().expect("settings lock");
            settings.tts_voice = Some(voice.clone());
            settings.tts_mix = Some(mix.to_json().to_string());
            Settings::save(&self.db, &settings).map_err(|error| {
                AppError::new(codes::SERVICE_FAILED, format!("save tts voice: {error}"))
            })?;
        }
        Ok((voice, mix))
    }

    pub async fn ensure(&self) -> Result<Value, AppError> {
        let status = self.status_value().await;
        if status.get("loaded").and_then(Value::as_bool) == Some(true) {
            return Ok(status);
        }
        Err(AppError::new(
            codes::SERVICE_FAILED,
            "Start a TTS model in Local Models first",
        ))
    }

    pub async fn load(&self, data_dir: &Path, body: &Value) -> Result<Value, AppError> {
        let request = parse_load_request(data_dir, body)?;
        let model_id = request.model_id().to_string();
        {
            let mut engine = self.engine.lock().await;
            tokio::task::block_in_place(|| match request {
                LoadRequest::Mili(paths) => engine.load_mili(paths),
                LoadRequest::Bean(paths) => engine.load_bean(paths),
            })
            .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
            let voice = self.current_voice();
            if let Ok(mut last) = self.last_status.lock() {
                *last = status_json(&engine, &voice, false);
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
        let matches = engine.unload(model_id);
        let voice = self.current_voice();
        if let Ok(mut last) = self.last_status.lock() {
            *last = status_json(&engine, &voice, false);
        }
        Ok(json!({
            "modelId": model_id,
            "unloaded": matches,
        }))
    }

    pub async fn speak(&self, text: &str, voice: Option<&str>) -> Result<Speech, String> {
        let mut engine = self.engine.lock().await;
        let stored = self
            .settings
            .read()
            .expect("settings lock")
            .tts_voice
            .clone();
        let (engine_id, chosen) = engine.resolve_target(voice, stored.as_deref())?;
        let mix = self.current_mix();
        tokio::task::block_in_place(|| engine.speak(text, engine_id, &chosen, Some(&mix)))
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
        self.streams.lock().expect("tts streams lock").clear();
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
                let mix = request.body.get("mix");
                let (voice, mix) = self.set_voice_config(voice, mix)?;
                Ok(json!({ "voice": voice, "mix": mix.to_json() }))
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
        if !self.engine.lock().await.loaded() {
            return Err(AppError::new(
                codes::SERVICE_FAILED,
                "Start a TTS model in Local Models first",
            ));
        }
        if stream && !play {
            let stored = self
                .settings
                .read()
                .expect("settings lock")
                .tts_voice
                .clone();
            let engine = self.engine.lock().await;
            if let Ok((engine_id, chosen)) = engine.resolve_target(voice.as_deref(), stored.as_deref()) {
                if engine_id == "mili-tts" {
                    drop(engine);
                    return self.speak_stream(text, Some(&chosen)).await;
                }
            }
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
        let engine = self.engine.lock().await;
        let chosen = persist_voice(voice.unwrap_or("")).to_string();
        let mix = self.current_mix();
        let (utterance, first) = tokio::task::block_in_place(|| -> Result<_, String> {
            let utterance = engine.prepare(text, Some(&chosen))?.with_mix(mix);
            let pcm = engine.synthesize_prepared(&utterance, 0)?;
            let speech = speech_from_pcm(&pcm, utterance.sample_rate, utterance.voice.clone());
            Ok((utterance, speech))
        })
        .map_err(|error| AppError::new(codes::SERVICE_FAILED, error))?;
        drop(engine);
        let parts = utterance.sentence_count();
        let id = self.store_clip(&first);
        self.store_stream(id.clone(), utterance, first.clone());
        if parts > 1 {
            self.prefetch_stream(id.clone());
        }
        Ok(speech_json(&id, &first, 0, parts, parts > 1))
    }

    pub(crate) async fn speak_next_json(&self, body: Value) -> Result<Value, AppError> {
        let id = body
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| AppError::new(codes::INVALID_ARGUMENTS, "id is required"))?;
        loop {
            let (claimed, index, utterance) = {
                let mut streams = self.streams.lock().expect("tts streams lock");
                let job = streams.get_mut(id).ok_or_else(|| {
                    AppError::new(codes::NOT_FOUND, format!("tts stream not found: {id}"))
                })?;
                if let Some(error) = job.error.clone() {
                    return Err(AppError::new(codes::SERVICE_FAILED, error));
                }
                if job.cursor >= job.parts.len() {
                    return Ok(json!({
                        "id": id,
                        "done": true,
                        "hasMore": false,
                    }));
                }
                let index = job.cursor;
                if let Some(speech) = job.parts.get(index).and_then(|part| part.clone()) {
                    job.cursor += 1;
                    let parts = job.utterance.sentence_count();
                    return Ok(speech_json(id, &speech, index, parts, index + 1 < parts));
                }
                let claimed = job.inflight.insert(index);
                (claimed, index, job.utterance.clone())
            };
            if claimed {
                match self.synthesize_part(&utterance, index).await {
                    Ok(speech) => self.finish_part(id, index, Ok(speech)),
                    Err(error) => {
                        self.finish_part(id, index, Err(error.clone()));
                        return Err(AppError::new(codes::SERVICE_FAILED, error));
                    }
                }
                continue;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    fn store_stream(&self, id: String, utterance: PreparedUtterance, first: Speech) {
        let mut parts = vec![None; utterance.sentence_count().max(1)];
        if let Some(slot) = parts.get_mut(0) {
            *slot = Some(first);
        }
        let mut streams = self.streams.lock().expect("tts streams lock");
        evict_oldest(&mut streams, MAX_CLIPS);
        streams.insert(
            id,
            StreamJob {
                utterance,
                parts,
                cursor: 1,
                inflight: HashSet::new(),
                error: None,
                created: Instant::now(),
            },
        );
    }

    fn prefetch_stream(&self, id: String) {
        let engine = Arc::clone(&self.engine);
        let streams = Arc::clone(&self.streams);
        tokio::spawn(async move {
            loop {
                let work = {
                    let mut jobs = streams.lock().expect("tts streams lock");
                    let Some(job) = jobs.get_mut(&id) else { return };
                    if job.error.is_some() {
                        return;
                    }
                    match job.parts.iter().enumerate().find_map(|(index, part)| {
                        if part.is_none() && job.inflight.insert(index) {
                            Some((index, job.utterance.clone()))
                        } else {
                            None
                        }
                    }) {
                        Some(work) => Some(work),
                        None if job.parts.iter().all(Option::is_some) => return,
                        None => None,
                    }
                };
                let Some((index, utterance)) = work else {
                    tokio::time::sleep(std::time::Duration::from_millis(15)).await;
                    continue;
                };
                let result = synthesize_part_with(&engine, &utterance, index).await;
                finish_part_on(&streams, &id, index, result);
            }
        });
    }

    async fn synthesize_part(
        &self,
        utterance: &PreparedUtterance,
        index: usize,
    ) -> Result<Speech, String> {
        synthesize_part_with(&self.engine, utterance, index).await
    }

    fn finish_part(&self, id: &str, index: usize, result: Result<Speech, String>) {
        finish_part_on(&self.streams, id, index, result);
    }
}

async fn synthesize_part_with(
    engine: &Arc<tokio::sync::Mutex<TtsSlot>>,
    utterance: &PreparedUtterance,
    index: usize,
) -> Result<Speech, String> {
    let engine = engine.lock().await;
    tokio::task::block_in_place(|| {
        let pcm = engine.synthesize_prepared(utterance, index)?;
        Ok(speech_from_pcm(
            &pcm,
            utterance.sample_rate,
            utterance.voice.clone(),
        ))
    })
}

fn finish_part_on(
    streams: &Arc<Mutex<HashMap<String, StreamJob>>>,
    id: &str,
    index: usize,
    result: Result<Speech, String>,
) {
    let mut jobs = streams.lock().expect("tts streams lock");
    let Some(job) = jobs.get_mut(id) else { return };
    job.inflight.remove(&index);
    match result {
        Ok(speech) => {
            if index < job.parts.len() {
                job.parts[index] = Some(speech);
            }
        }
        Err(error) => job.error = Some(error),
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

enum LoadRequest {
    Mili(LoadPaths),
    Bean(bean::LoadPaths),
}

impl LoadRequest {
    fn model_id(&self) -> &str {
        match self {
            Self::Mili(paths) => &paths.model_id,
            Self::Bean(paths) => &paths.model_id,
        }
    }
}

fn parse_load_request(data_dir: &Path, body: &Value) -> Result<LoadRequest, AppError> {
    let engine = body
        .get("engine")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("mili-tts");
    match engine {
        "mili-tts" => parse_mili_paths(data_dir, body).map(LoadRequest::Mili),
        "zhima-tts" | "lvdou-tts" => parse_bean_paths(data_dir, body, engine).map(LoadRequest::Bean),
        other => Err(AppError::new(
            codes::INVALID_ARGUMENTS,
            format!("unsupported TTS engine {other}"),
        )),
    }
}

fn parse_mili_paths(data_dir: &Path, body: &Value) -> Result<LoadPaths, AppError> {
    let model_id = required_model_id(body)?;
    let files = required_files(body)?;
    let required = |key: &str| required_file(data_dir, files, key);
    let mut voices = HashMap::new();
    for voice in VOICES {
        voices.insert(voice.id.to_string(), required(voice.id)?);
    }
    Ok(LoadPaths {
        model_id,
        trunk: required("trunk")?,
        yomi: required("yomi")?,
        voices,
    })
}

fn parse_bean_paths(
    data_dir: &Path,
    body: &Value,
    engine: &str,
) -> Result<bean::LoadPaths, AppError> {
    let kind = BeanKind::parse(engine).ok_or_else(|| {
        AppError::new(
            codes::INVALID_ARGUMENTS,
            format!("unsupported TTS engine {engine}"),
        )
    })?;
    let model_id = required_model_id(body)?;
    let files = required_files(body)?;
    Ok(bean::LoadPaths {
        model_id,
        kind,
        tts_wasm: required_file(data_dir, files, "ttsWasm")?,
        g2p_wasm: required_file(data_dir, files, "g2pWasm")?,
        g2p: required_file(data_dir, files, "g2p")?,
        voice: required_file(data_dir, files, "voice")?,
    })
}

fn required_model_id(body: &Value) -> Result<String, AppError> {
    body.get("modelId")
        .or_else(|| body.get("model_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| AppError::new(codes::INVALID_ARGUMENTS, "modelId is required"))
}

fn required_files(body: &Value) -> Result<&serde_json::Map<String, Value>, AppError> {
    body.get("files")
        .and_then(Value::as_object)
        .ok_or_else(|| AppError::new(codes::INVALID_ARGUMENTS, "files is required"))
}

fn required_file(
    data_dir: &Path,
    files: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<PathBuf, AppError> {
    let raw = files
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            AppError::new(codes::INVALID_ARGUMENTS, format!("files.{key} is required"))
        })?;
    resolve_under(data_dir, raw)
}

fn attach_mix(value: &mut Value, mix: &Mix) {
    if let Some(object) = value.as_object_mut() {
        object.insert("mix".into(), mix.to_json());
    }
}

fn status_json(engine: &TtsSlot, voice: &str, busy: bool) -> Value {
    let engine_id = engine.engine_id();
    let loaded = engine.loaded();
    json!({
        "engine": engine_id,
        "repo": repo_for(engine_id),
        "voice": voice,
        "ready": loaded,
        "loaded": loaded,
        "busy": busy,
        "modelId": engine.model_id_for(engine_id),
        "voices": engine.voices(),
        "engines": engine.engine_entries(),
        "files": Value::Null,
    })
}

fn repo_for(engine: &str) -> &'static str {
    match engine {
        "zhima-tts" => "di404/zhima-tts",
        "lvdou-tts" => "di404/lvdou-tts",
        _ => HF_REPO,
    }
}

fn engine_for_voice(id: &str) -> &'static str {
    if bean::ZHIMA_VOICES.iter().any(|voice| voice.id == id) {
        "zhima-tts"
    } else if bean::LVDOU_VOICES.iter().any(|voice| voice.id == id) {
        "lvdou-tts"
    } else {
        "mili-tts"
    }
}

fn normalize_for(engine: &str, voice: Option<&str>) -> &'static str {
    match engine {
        "zhima-tts" => bean::normalize_voice(BeanKind::Zhima, voice),
        "lvdou-tts" => bean::normalize_voice(BeanKind::Lvdou, voice),
        _ => normalize_voice(voice),
    }
}

fn persist_voice(voice: &str) -> &'static str {
    let id = voice.trim();
    if voice_by_id(id).is_some() {
        return voice_by_id(id).unwrap().id;
    }
    if let Some(found) = bean::find_voice(id) {
        return found.id;
    }
    DEFAULT_VOICE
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
            "List on-device TTS voices (mili-tts, zhima-tts, lvdou-tts) and which catalog models are loaded in the harness.",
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
            "Return host TTS status. Does not download weights. Download a catalog TTS in Local Models and start the matching built-in runtime first. Multiple TTS engines can run at once.",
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
            "Speak text with an on-device TTS engine running in the harness. Plays on the host and returns duration. Voices follow the started engine: mili-tts (suqing/linxi/luchuan), zhima, or lvdou knobs.",
            json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "Text to speak (Chinese and/or English)." },
                    "voice": { "type": "string", "description": "Voice id from a started engine, e.g. suqing, zhima, lvdou." }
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
            "Show Local Models so the user can download and start a TTS catalog model. Display only.",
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
        assert_eq!(host.set_voice("zhima").unwrap(), "zhima");
        assert_eq!(host.set_voice("lvdou").unwrap(), "lvdou");
        assert_eq!(host.set_voice("robot").unwrap(), "robot");
        assert_eq!(host.set_voice("nope").unwrap(), xgrass_tts::DEFAULT_VOICE);
        assert_eq!(host.current_voice(), xgrass_tts::DEFAULT_VOICE);
        let mix = json!({ "pitch": 6.5, "place": "phone", "crowd": 3 });
        let (voice, saved) = host.set_voice_config("child", Some(&mix)).unwrap();
        assert_eq!(voice, "child");
        assert!((saved.pitch - 6.5).abs() < f32::EPSILON);
        assert_eq!(saved.place.as_str(), "phone");
        assert_eq!(saved.crowd, 3);
        assert_eq!(host.current_mix().place.as_str(), "phone");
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
