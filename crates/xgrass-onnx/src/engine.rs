//! ONNX session pool keyed by Local Models `model_id`.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::Serialize;

use crate::sensevoice::{
    audio_from_request, normalize_language, normalize_text_norm, SenseVoiceFiles, SenseVoiceModel,
};
use crate::vad::StreamSession;
use crate::{ASR_MODE, SENSEVOICE_FAMILY};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    SenseVoice,
}

impl Family {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            SENSEVOICE_FAMILY => Ok(Self::SenseVoice),
            other => Err(format!("unsupported ONNX family {other:?}")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::SenseVoice => SENSEVOICE_FAMILY,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Asr,
}

impl Mode {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            ASR_MODE => Ok(Self::Asr),
            other => Err(format!("unsupported ONNX mode {other:?}")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Asr => ASR_MODE,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LoadSpec {
    pub model_id: String,
    pub family: Family,
    pub mode: Mode,
    pub main: PathBuf,
    pub tokens: PathBuf,
    pub cmvn: PathBuf,
    pub vad: PathBuf,
    pub config: Option<PathBuf>,
    pub bpe: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub model_id: String,
    pub family: String,
    pub mode: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub ready: bool,
    pub loaded: bool,
    pub model_id: Option<String>,
    pub family: Option<String>,
    pub backend: String,
    pub vad: bool,
    pub sessions: Vec<SessionInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    pub text: String,
    pub language: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamChunk {
    pub utterances: Vec<String>,
    /// Latest in-progress transcript. `None` means keep the previous overlay;
    /// `Some("")` clears it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partial: Option<String>,
    pub speaking: bool,
    pub language: String,
}

struct Loaded {
    info: SessionInfo,
    sensevoice: SenseVoiceModel,
}

/// Host ONNX Runtime pool. Not responsible for downloads.
pub struct Engine {
    sessions: HashMap<String, Loaded>,
    stream: Option<StreamSession>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            sessions: HashMap::new(),
            stream: None,
        }
    }

    pub fn status(&self) -> Status {
        let sessions: Vec<SessionInfo> = self
            .sessions
            .values()
            .map(|loaded| loaded.info.clone())
            .collect();
        let asr = sessions.iter().find(|item| item.mode == ASR_MODE);
        Status {
            ready: asr.is_some(),
            loaded: asr.is_some(),
            model_id: asr.map(|item| item.model_id.clone()),
            family: asr.map(|item| item.family.clone()),
            backend: crate::preferred_backend().to_string(),
            vad: asr.is_some(),
            sessions,
        }
    }

    pub fn load(&mut self, spec: LoadSpec) -> Result<SessionInfo, String> {
        let model_id = spec.model_id.trim();
        if model_id.is_empty() || model_id.len() > 64 {
            return Err("modelId is required".into());
        }
        if spec.mode != Mode::Asr || spec.family != Family::SenseVoice {
            return Err("only family=sensevoice mode=asr is supported".into());
        }
        let files = SenseVoiceFiles {
            main: spec.main,
            tokens: spec.tokens,
            cmvn: spec.cmvn,
            vad: spec.vad,
            config: spec.config,
            bpe: spec.bpe,
        };
        let sensevoice = SenseVoiceModel::load(&files)?;
        self.stream = None;
        let info = SessionInfo {
            model_id: model_id.to_string(),
            family: spec.family.as_str().to_string(),
            mode: spec.mode.as_str().to_string(),
        };
        self.sessions.insert(
            model_id.to_string(),
            Loaded {
                info: info.clone(),
                sensevoice,
            },
        );
        Ok(info)
    }

    pub fn unload(&mut self, model_id: &str) -> bool {
        let removed = self.sessions.remove(model_id.trim()).is_some();
        if removed {
            self.stream = None;
        }
        removed
    }

    pub fn transcribe(
        &self,
        wav: Option<&[u8]>,
        pcm: Option<&[f32]>,
        pcm_rate: Option<u32>,
        language: Option<&str>,
        text_norm: Option<&str>,
        model_id: Option<&str>,
    ) -> Result<Transcript, String> {
        let loaded = match model_id.map(str::trim).filter(|id| !id.is_empty()) {
            Some(id) => self
                .sessions
                .get(id)
                .ok_or_else(|| format!("ONNX model {id} is not loaded"))?,
            None => self
                .sessions
                .values()
                .find(|item| item.info.mode == ASR_MODE)
                .ok_or_else(|| "no SenseVoice ASR session is loaded".to_string())?,
        };
        let (samples, rate) = audio_from_request(wav, pcm, pcm_rate)?;
        let language = normalize_language(language);
        let text_norm = normalize_text_norm(text_norm);
        loaded
            .sensevoice
            .transcribe(&samples, rate, &language, &text_norm)
    }

    pub fn stream_push(
        &mut self,
        wav: Option<&[u8]>,
        pcm: Option<&[f32]>,
        pcm_rate: Option<u32>,
        language: Option<&str>,
        text_norm: Option<&str>,
        model_id: Option<&str>,
        reset: bool,
        flush: bool,
    ) -> Result<StreamChunk, String> {
        let language = normalize_language(language);
        let text_norm = normalize_text_norm(text_norm);
        if reset {
            self.stream = None;
        }
        if self.stream.is_none() {
            self.stream = Some(StreamSession::new());
        }
        let Engine { sessions, stream } = self;
        let loaded = match model_id.map(str::trim).filter(|id| !id.is_empty()) {
            Some(id) => sessions
                .get(id)
                .ok_or_else(|| format!("ONNX model {id} is not loaded"))?,
            None => sessions
                .values()
                .find(|item| item.info.mode == ASR_MODE)
                .ok_or_else(|| "no SenseVoice ASR session is loaded".to_string())?,
        };
        let has_audio = wav.is_some() || pcm.map(|samples| !samples.is_empty()).unwrap_or(false);
        let mut utterances = Vec::new();
        let mut partial = None;
        if has_audio {
            let (samples, rate) = audio_from_request(wav, pcm, pcm_rate)?;
            let pushed = stream.as_mut().expect("stream session").push(
                loaded.sensevoice.vad(),
                &samples,
                rate,
                false,
            )?;
            transcribe_clips(
                &loaded.sensevoice,
                &pushed.segments,
                &language,
                &text_norm,
                &mut utterances,
            )?;
            if let Some(clip) = pushed.partial.as_deref() {
                partial = transcribe_text(&loaded.sensevoice, clip, &language, &text_norm)?;
            }
        }
        if flush {
            let pushed = stream.as_mut().expect("stream session").push(
                loaded.sensevoice.vad(),
                &[],
                crate::TARGET_SAMPLE_RATE,
                true,
            )?;
            transcribe_clips(
                &loaded.sensevoice,
                &pushed.segments,
                &language,
                &text_norm,
                &mut utterances,
            )?;
            *stream = None;
            partial = Some(String::new());
        }
        let speaking = stream
            .as_ref()
            .map(StreamSession::speaking)
            .unwrap_or(false);
        if !speaking && partial.is_none() {
            partial = Some(String::new());
        }
        Ok(StreamChunk {
            utterances,
            partial,
            speaking,
            language,
        })
    }
}

fn transcribe_clips(
    model: &SenseVoiceModel,
    clips: &[Vec<f32>],
    language: &str,
    text_norm: &str,
    utterances: &mut Vec<String>,
) -> Result<(), String> {
    for clip in clips {
        if let Some(text) = transcribe_text(model, clip, language, text_norm)? {
            if !text.is_empty() {
                utterances.push(text);
            }
        }
    }
    Ok(())
}

fn transcribe_text(
    model: &SenseVoiceModel,
    clip: &[f32],
    language: &str,
    text_norm: &str,
) -> Result<Option<String>, String> {
    let out = model.transcribe(clip, crate::TARGET_SAMPLE_RATE, language, text_norm)?;
    let text = out.text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    Ok(Some(text.to_string()))
}

#[cfg(test)]
mod tests {
    use super::{Engine, Family, LoadSpec, Mode};
    use std::path::PathBuf;

    #[test]
    fn unknown_family_is_rejected_before_ort() {
        let mut engine = Engine::new();
        let error = engine
            .load(LoadSpec {
                model_id: "m1".into(),
                family: Family::SenseVoice,
                mode: Mode::Asr,
                main: PathBuf::from("/nope/model.onnx"),
                tokens: PathBuf::from("/nope/tokens.json"),
                cmvn: PathBuf::from("/nope/am.mvn"),
                vad: PathBuf::from("/nope/silero_vad.onnx"),
                config: None,
                bpe: None,
            })
            .expect_err("missing files");
        assert!(error.contains("missing"), "{error}");
        assert!(!engine.status().ready);
    }

    #[test]
    fn family_parse_rejects_unknown() {
        assert!(Family::parse("whisper").is_err());
        assert_eq!(Family::parse("sensevoice").unwrap().as_str(), "sensevoice");
        assert_eq!(Mode::parse("asr").unwrap().as_str(), "asr");
        let expected = if cfg!(target_vendor = "apple") {
            "coreml"
        } else {
            "cpu"
        };
        assert_eq!(Engine::new().status().backend, expected);
    }
}
