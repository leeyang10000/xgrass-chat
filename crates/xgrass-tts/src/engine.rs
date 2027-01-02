//! Load mili-tts GGUF weights and turn text into 24 kHz PCM / WAV.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use chibi_tts::film::FilmAdapter;
use chibi_tts::model::{Model, Options};
use en_frontend::EnFrontend;
use serde::Serialize;
use zh_frontend::{MiliYomiZh, ZhFrontend};

use crate::bilingual::read_sentences;
use crate::catalog::{
    hf_url, local_path, normalize_voice, required_files, voice_by_id, ModelFile, ModelKind,
    DEFAULT_VOICE, VOICES,
};
use crate::mix::Mix;
use crate::wav::encode_pcm16_wav;

const MIN_FILE_BYTES: u64 = 1024;
const MAX_TEXT_CHARS: usize = 8_000;
const SENTENCE_GAP_SECS: f32 = 0.12;
const PEAK_LIMIT: f32 = 0.99;

/// Files needed to load the host engine from Local Models (not `$XGRASS_HOME/tts`).
#[derive(Debug, Clone)]
pub struct LoadPaths {
    pub model_id: String,
    pub trunk: PathBuf,
    pub yomi: PathBuf,
    pub voices: HashMap<String, PathBuf>,
}

/// Snapshot of cache + loaded engine state.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub ready: bool,
    pub loaded: bool,
    pub model_id: Option<String>,
    pub default_voice: String,
    pub voices: Vec<VoiceStatus>,
    pub files: Vec<FileStatus>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStatus {
    pub id: String,
    pub name_zh: String,
    pub name_en: String,
    pub gender: String,
    pub ready: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileStatus {
    pub id: String,
    pub kind: String,
    pub present: bool,
    pub bytes: u64,
}

#[derive(Debug, Clone)]
pub struct Speech {
    pub wav: Vec<u8>,
    pub sample_rate: u32,
    pub duration_ms: u64,
    pub voice: String,
}

struct Loaded {
    zh: ZhFrontend,
    en: EnFrontend,
    yomi: Option<MiliYomiZh>,
    trunk: Model<'static>,
    symbols_to_id: HashMap<String, usize>,
    adapters: HashMap<String, FilmAdapter<'static>>,
    sample_rate: u32,
}

/// On-device mili-tts engine. Catalog downloads live in Local Models; `cache_dir`
/// is only used by [`Engine::ensure`] tests and leftover `$XGRASS_HOME/tts` files.
pub struct Engine {
    cache_dir: PathBuf,
    client: reqwest::Client,
    loaded: Option<Loaded>,
    loaded_id: Option<String>,
}

impl Engine {
    pub fn new(cache_dir: impl Into<PathBuf>) -> Self {
        Self {
            cache_dir: cache_dir.into(),
            client: reqwest::Client::builder()
                .user_agent("xgrass-chat-tts/0.1")
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
            loaded: None,
            loaded_id: None,
        }
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    pub fn status(&self) -> Status {
        let files: Vec<FileStatus> = required_files()
            .iter()
            .map(|file| {
                let path = local_path(&self.cache_dir, file);
                let bytes = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
                FileStatus {
                    id: file.id.to_string(),
                    kind: match file.kind {
                        ModelKind::Trunk => "trunk".into(),
                        ModelKind::Yomi => "yomi".into(),
                        ModelKind::Voice => "voice".into(),
                    },
                    present: bytes >= MIN_FILE_BYTES,
                    bytes,
                }
            })
            .collect();
        let present: HashMap<&str, bool> = files
            .iter()
            .map(|file| (file.id.as_str(), file.present))
            .collect();
        let trunk_ready = present.get("trunk") == Some(&true);
        let voices: Vec<VoiceStatus> = VOICES
            .iter()
            .map(|voice| VoiceStatus {
                id: voice.id.to_string(),
                name_zh: voice.name_zh.to_string(),
                name_en: voice.name_en.to_string(),
                gender: voice.gender.to_string(),
                ready: trunk_ready && present.get(voice.id) == Some(&true),
            })
            .collect();
        let files_ready = trunk_ready
            && present.get("yomi") == Some(&true)
            && VOICES
                .iter()
                .all(|voice| present.get(voice.id) == Some(&true));
        let loaded = self.loaded.is_some();
        Status {
            ready: loaded,
            loaded,
            model_id: self.loaded_id.clone(),
            default_voice: DEFAULT_VOICE.to_string(),
            voices: voices
                .into_iter()
                .map(|mut voice| {
                    if loaded {
                        voice.ready = true;
                    } else if !files_ready {
                        voice.ready = false;
                    }
                    voice
                })
                .collect(),
            files,
        }
    }

    /// Download any missing GGUF files. Safe to call repeatedly.
    pub async fn ensure(&self) -> Result<Status, String> {
        std::fs::create_dir_all(&self.cache_dir)
            .map_err(|error| format!("create tts cache {}: {error}", self.cache_dir.display()))?;
        for file in required_files() {
            let dest = local_path(&self.cache_dir, file);
            if dest.is_file()
                && std::fs::metadata(&dest)
                    .map(|meta| meta.len() >= MIN_FILE_BYTES)
                    .unwrap_or(false)
            {
                continue;
            }
            download_file(&self.client, file, &dest).await?;
        }
        Ok(self.status())
    }

    /// Load trunk + yomi + adapters from catalog paths. Replaces any previous session.
    pub fn load_from(&mut self, paths: LoadPaths) -> Result<(), String> {
        self.unload();
        for voice in VOICES {
            if !paths.voices.contains_key(voice.id) {
                return Err(format!("missing voice adapter {}", voice.id));
            }
        }
        let en = EnFrontend::new();
        let yomi_bytes =
            std::fs::read(&paths.yomi).map_err(|error| format!("read yomi: {error}"))?;
        let yomi = Some(MiliYomiZh::from_bytes(&yomi_bytes)?);
        let trunk_bytes = leak_file(&paths.trunk)?;
        let trunk_file = chibi_core::gguf::read(trunk_bytes)?;
        let trunk = Model::new(&trunk_file)?;
        let symbols_to_id: HashMap<String, usize> = trunk
            .config
            .symbols
            .iter()
            .enumerate()
            .map(|(id, sym)| (sym.clone(), id))
            .collect();
        let sample_rate = if trunk.config.sample_rate.is_finite() && trunk.config.sample_rate > 0.0
        {
            trunk.config.sample_rate.round() as u32
        } else {
            24_000
        };
        let mut adapters = HashMap::new();
        for voice in VOICES {
            let path = paths
                .voices
                .get(voice.id)
                .ok_or_else(|| format!("missing voice adapter {}", voice.id))?;
            let bytes = leak_file(path)?;
            let gguf = chibi_core::gguf::read(bytes)?;
            let adapter = FilmAdapter::new(&gguf, &trunk.config)?;
            adapters.insert(voice.id.to_string(), adapter);
        }
        self.loaded = Some(Loaded {
            zh: ZhFrontend::new(),
            en,
            yomi,
            trunk,
            symbols_to_id,
            adapters,
            sample_rate,
        });
        self.loaded_id = Some(paths.model_id);
        self.warmup();
        Ok(())
    }

    /// Load from the legacy cache directory. Prefer [`Engine::load_from`].
    pub fn load(&mut self) -> Result<(), String> {
        if self.loaded.is_some() {
            return Ok(());
        }
        let mut voices = HashMap::new();
        for file in required_files()
            .iter()
            .filter(|file| file.kind == ModelKind::Voice)
        {
            voices.insert(file.id.to_string(), local_path(&self.cache_dir, file));
        }
        self.load_from(LoadPaths {
            model_id: "cache".into(),
            trunk: local_path(&self.cache_dir, &crate::catalog::TRUNK),
            yomi: local_path(&self.cache_dir, &crate::catalog::YOMI),
            voices,
        })
    }

    pub fn unload(&mut self) {
        self.loaded = None;
        self.loaded_id = None;
    }

    /// Phonemize `text` into per-sentence token ids. Synthesis stays on
    /// [`Self::synthesize_prepared`] so the first sentence can start playing
    /// before the rest of the utterance is done.
    pub fn prepare(&self, text: &str, voice: Option<&str>) -> Result<PreparedUtterance, String> {
        let voice = normalize_voice(voice).to_string();
        let text = text.trim();
        if text.is_empty() {
            return Err("text is required".into());
        }
        if text.chars().count() > MAX_TEXT_CHARS {
            return Err(format!("text exceeds {MAX_TEXT_CHARS} characters"));
        }
        let loaded = self
            .loaded
            .as_ref()
            .ok_or_else(|| "Start mili-tts in Local Models first".to_string())?;
        if !loaded.adapters.contains_key(&voice) {
            return Err(format!("voice {voice} is not loaded"));
        }
        let sentences = read_sentences(&loaded.zh, &loaded.en, loaded.yomi.as_ref(), text);
        if sentences.is_empty() {
            return Err("text produced no speakable tokens".into());
        }
        let prepared = sentences
            .iter()
            .map(|sentence| {
                Ok(PreparedSentence {
                    ids: resolve_symbol_ids(&loaded.symbols_to_id, &sentence.symbols)?,
                    stress: sentence
                        .tones
                        .iter()
                        .map(|&tone| usize::from(tone))
                        .collect(),
                    speed: sentence.default_speed,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(PreparedUtterance {
            voice,
            sample_rate: loaded.sample_rate,
            sentences: prepared,
            mix: Mix::plain(),
        })
    }

    pub fn synthesize_prepared(
        &self,
        utterance: &PreparedUtterance,
        index: usize,
    ) -> Result<Vec<f32>, String> {
        let pcm = self.synthesize_sentence(utterance, index)?;
        Ok(utterance.finish(pcm))
    }

    fn synthesize_sentence(
        &self,
        utterance: &PreparedUtterance,
        index: usize,
    ) -> Result<Vec<f32>, String> {
        let loaded = self
            .loaded
            .as_ref()
            .ok_or_else(|| "Start mili-tts in Local Models first".to_string())?;
        let film = loaded
            .adapters
            .get(&utterance.voice)
            .ok_or_else(|| format!("voice {} is not loaded", utterance.voice))?;
        let sentence = utterance.sentences.get(index).ok_or_else(|| {
            format!(
                "sentence {index} is out of range ({} sentences)",
                utterance.sentences.len()
            )
        })?;
        let options = utterance.options(sentence.speed);
        let started = Instant::now();
        let mut out = loaded.trunk.synthesize_with_film::<String>(
            &sentence.ids,
            &sentence.stress,
            &options,
            Some(film),
            None,
            None,
            Ok,
        )?;
        limit_peak(&mut out.audio)?;
        if index > 0 {
            let gap = (loaded.sample_rate as f32 * SENTENCE_GAP_SECS).round() as usize;
            let mut with_gap = vec![0.0f32; gap];
            with_gap.extend_from_slice(&out.audio);
            out.audio = with_gap;
        }
        tracing::info!(
            sentence = index,
            samples = out.audio.len(),
            ms = started.elapsed().as_millis() as u64,
            "tts sentence"
        );
        Ok(out.audio)
    }

    pub fn speak(&self, text: &str, voice: Option<&str>) -> Result<Speech, String> {
        self.speak_with(text, voice, None)
    }

    pub fn speak_with(
        &self,
        text: &str,
        voice: Option<&str>,
        mix: Option<&Mix>,
    ) -> Result<Speech, String> {
        let utterance = self
            .prepare(text, voice)?
            .with_mix(mix.cloned().unwrap_or_default());
        let mut audio = Vec::new();
        for index in 0..utterance.sentence_count() {
            audio.extend(self.synthesize_sentence(&utterance, index)?);
        }
        let audio = utterance.finish(audio);
        Ok(speech_from_pcm(
            &audio,
            utterance.sample_rate,
            utterance.voice,
        ))
    }

    fn warmup(&mut self) {
        let Ok(prepared) = self.prepare("你好", Some(DEFAULT_VOICE)) else {
            return;
        };
        let _ = self.synthesize_prepared(&prepared, 0);
    }
}

/// Tokenized utterance. Cheap to clone; acoustic work stays on the engine.
#[derive(Debug, Clone)]
pub struct PreparedUtterance {
    pub voice: String,
    pub sample_rate: u32,
    sentences: Vec<PreparedSentence>,
    mix: Mix,
}

impl PreparedUtterance {
    pub fn with_mix(mut self, mix: Mix) -> Self {
        self.mix = mix;
        self
    }

    fn options(&self, base_speed: f32) -> Options {
        Options {
            voice: 0,
            speed: (base_speed * self.mix.speed).clamp(0.25, 4.0),
            // The vocoder expects an offset in natural-log F0, not semitones.
            pitch_shift: self.mix.pitch * (std::f32::consts::LN_2 / 12.0),
            pitch_range: self.mix.range,
            seed: 0,
        }
    }

    fn finish(&self, pcm: Vec<f32>) -> Vec<f32> {
        let post = Mix {
            pitch: 0.0,
            range: 1.0,
            speed: 1.0,
            ..self.mix.clone()
        };
        post.process(pcm, self.sample_rate, false)
    }

    pub fn sentence_count(&self) -> usize {
        self.sentences.len()
    }
}

#[derive(Debug, Clone)]
struct PreparedSentence {
    ids: Vec<usize>,
    stress: Vec<usize>,
    speed: f32,
}

pub fn speech_from_pcm(audio: &[f32], sample_rate: u32, voice: impl Into<String>) -> Speech {
    let rate = sample_rate.max(1);
    let duration_ms = ((audio.len() as f64) * 1000.0 / f64::from(rate)).round() as u64;
    Speech {
        wav: encode_pcm16_wav(audio, rate),
        sample_rate: rate,
        duration_ms,
        voice: voice.into(),
    }
}

fn resolve_symbol_ids(
    symbols_to_id: &HashMap<String, usize>,
    symbols: &[String],
) -> Result<Vec<usize>, String> {
    symbols
        .iter()
        .map(|sym| {
            symbols_to_id
                .get(sym)
                .copied()
                .ok_or_else(|| format!("unknown symbol {sym}"))
        })
        .collect()
}

fn limit_peak(audio: &mut [f32]) -> Result<(), String> {
    let mut loudest = 0.0f32;
    for &sample in audio.iter() {
        if !sample.is_finite() {
            return Err("synthesized audio contained a non-finite sample".into());
        }
        loudest = loudest.max(sample.abs());
    }
    if loudest > PEAK_LIMIT {
        let scale = PEAK_LIMIT / loudest;
        for sample in audio.iter_mut() {
            *sample *= scale;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Engine, Mix, PreparedUtterance};

    #[test]
    fn mili_applies_prosody_only_in_the_vocoder() {
        let utterance = PreparedUtterance {
            voice: "suqing".into(),
            sample_rate: 24_000,
            sentences: vec![],
            mix: Mix {
                pitch: 12.0,
                speed: 1.5,
                range: 0.5,
                ..Mix::plain()
            },
        };
        let options = utterance.options(0.9);
        assert!((options.pitch_shift.exp() - 2.0).abs() < 1e-6);
        assert!((options.speed - 1.35).abs() < 1e-6);
        assert_eq!(options.pitch_range, 0.5);
        let pcm = vec![0.0, -0.1, 0.3, -0.002, 0.0];
        assert_eq!(utterance.finish(pcm.clone()), pcm);
    }

    #[test]
    fn prepare_without_load_asks_to_start_model() {
        let engine = Engine::new(std::env::temp_dir().join("xgrass-tts-prepare-test"));
        let error = engine.prepare("你好", None).unwrap_err();
        assert!(
            error.contains("Local Models"),
            "unexpected prepare error: {error}"
        );
    }
}

fn leak_file(path: &Path) -> Result<&'static [u8], String> {
    let bytes = std::fs::read(path).map_err(|error| format!("read {}: {error}", path.display()))?;
    if (bytes.len() as u64) < MIN_FILE_BYTES {
        return Err(format!(
            "{} is too small to be a GGUF model",
            path.display()
        ));
    }
    Ok(Box::leak(bytes.into_boxed_slice()))
}

async fn download_file(
    client: &reqwest::Client,
    file: &ModelFile,
    dest: &Path,
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("create {}: {error}", parent.display()))?;
    }
    let url = hf_url(file);
    let response = client
        .get(&url)
        .send()
        .await
        .map_err(|error| format!("download {}: {error}", file.id))?;
    if !response.status().is_success() {
        return Err(format!(
            "download {} failed: HTTP {}",
            file.id,
            response.status()
        ));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| format!("read {} body: {error}", file.id))?;
    if (bytes.len() as u64) < MIN_FILE_BYTES {
        return Err(format!(
            "{} download was too small ({} bytes)",
            file.id,
            bytes.len()
        ));
    }
    let tmp = dest.with_extension("gguf.part");
    std::fs::write(&tmp, &bytes).map_err(|error| format!("write {}: {error}", tmp.display()))?;
    std::fs::rename(&tmp, dest).map_err(|error| format!("install {}: {error}", dest.display()))?;
    tracing::info!(id = file.id, path = %dest.display(), bytes = bytes.len(), "downloaded tts model");
    Ok(())
}

pub fn describe_voices() -> Vec<serde_json::Value> {
    VOICES
        .iter()
        .map(|voice| {
            serde_json::json!({
                "id": voice.id,
                "nameZh": voice.name_zh,
                "nameEn": voice.name_en,
                "gender": voice.gender,
            })
        })
        .collect()
}

pub fn voice_label(id: &str, locale: &str) -> String {
    match voice_by_id(id) {
        Some(voice) if locale.starts_with("zh") => voice.name_zh.to_string(),
        Some(voice) => voice.name_en.to_string(),
        None => id.to_string(),
    }
}
