//! Load mili-tts GGUF weights and turn text into 24 kHz PCM / WAV.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chibi_tts::film::FilmAdapter;
use chibi_tts::model::{Model, Options};
use en_frontend::EnFrontend;
use serde::Serialize;
use zh_frontend::{MiliYomiZh, ZhFrontend};

use crate::bilingual::read_sentences;
use crate::catalog::{
    hf_url, local_path, normalize_voice, required_files, voice_by_id, ModelFile, ModelKind, VOICES,
    DEFAULT_VOICE,
};
use crate::wav::encode_pcm16_wav;

const MIN_FILE_BYTES: u64 = 1024;
const MAX_TEXT_CHARS: usize = 8_000;
const SENTENCE_GAP_SECS: f32 = 0.12;
const PEAK_LIMIT: f32 = 0.99;

/// Snapshot of cache + loaded engine state.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub ready: bool,
    pub loaded: bool,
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

/// On-device mili-tts engine. Weights live under `cache_dir`.
pub struct Engine {
    cache_dir: PathBuf,
    client: reqwest::Client,
    loaded: Option<Loaded>,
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
        let voices = VOICES
            .iter()
            .map(|voice| VoiceStatus {
                id: voice.id.to_string(),
                name_zh: voice.name_zh.to_string(),
                name_en: voice.name_en.to_string(),
                gender: voice.gender.to_string(),
                ready: trunk_ready && present.get(voice.id) == Some(&true),
            })
            .collect();
        let ready = trunk_ready
            && present.get("yomi") == Some(&true)
            && VOICES.iter().all(|voice| present.get(voice.id) == Some(&true));
        Status {
            ready,
            loaded: self.loaded.is_some(),
            default_voice: DEFAULT_VOICE.to_string(),
            voices,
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

    /// Load trunk + yomi + adapters from disk. No-op when already loaded.
    pub fn load(&mut self) -> Result<(), String> {
        if self.loaded.is_some() {
            return Ok(());
        }
        let status = self.status();
        if !status.ready {
            return Err("tts models are not downloaded yet".into());
        }
        let en = EnFrontend::new();
        let yomi_bytes = std::fs::read(local_path(&self.cache_dir, &crate::catalog::YOMI))
            .map_err(|error| format!("read yomi: {error}"))?;
        let yomi = Some(MiliYomiZh::from_bytes(&yomi_bytes)?);
        let trunk_bytes = leak_file(&local_path(&self.cache_dir, &crate::catalog::TRUNK))?;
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
        for file in required_files()
            .iter()
            .filter(|file| file.kind == ModelKind::Voice)
        {
            let bytes = leak_file(&local_path(&self.cache_dir, file))?;
            let gguf = chibi_core::gguf::read(bytes)?;
            let adapter = FilmAdapter::new(&gguf, &trunk.config)?;
            adapters.insert(file.id.to_string(), adapter);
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
        Ok(())
    }

    pub fn speak(&mut self, text: &str, voice: Option<&str>) -> Result<Speech, String> {
        let voice = normalize_voice(voice).to_string();
        let text = text.trim();
        if text.is_empty() {
            return Err("text is required".into());
        }
        if text.chars().count() > MAX_TEXT_CHARS {
            return Err(format!("text exceeds {MAX_TEXT_CHARS} characters"));
        }
        if self.loaded.is_none() {
            self.load()?;
        }
        let loaded = self
            .loaded
            .as_ref()
            .ok_or_else(|| "tts engine failed to load".to_string())?;
        let film = loaded
            .adapters
            .get(&voice)
            .ok_or_else(|| format!("voice {voice} is not loaded"))?;
        let sentences = read_sentences(&loaded.zh, &loaded.en, loaded.yomi.as_ref(), text);
        if sentences.is_empty() {
            return Err("text produced no speakable tokens".into());
        }
        let mut audio = Vec::new();
        let gap = (loaded.sample_rate as f32 * SENTENCE_GAP_SECS).round() as usize;
        for (index, sentence) in sentences.iter().enumerate() {
            if index > 0 {
                audio.extend(std::iter::repeat_n(0.0f32, gap));
            }
            let ids = resolve_symbol_ids(&loaded.symbols_to_id, &sentence.symbols)?;
            let stress: Vec<usize> = sentence.tones.iter().map(|&tone| usize::from(tone)).collect();
            let options = Options {
                voice: 0,
                speed: sentence.default_speed,
                pitch_shift: 0.0,
                pitch_range: 1.0,
                seed: 0,
            };
            let mut out = loaded.trunk.synthesize_with_film::<String>(
                &ids,
                &stress,
                &options,
                Some(film),
                None,
                None,
                Ok,
            )?;
            limit_peak(&mut out.audio)?;
            audio.extend_from_slice(&out.audio);
        }
        let duration_ms =
            ((audio.len() as f64) * 1000.0 / f64::from(loaded.sample_rate.max(1))).round() as u64;
        let wav = encode_pcm16_wav(&audio, loaded.sample_rate);
        Ok(Speech {
            wav,
            sample_rate: loaded.sample_rate,
            duration_ms,
            voice,
        })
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

fn leak_file(path: &Path) -> Result<&'static [u8], String> {
    let bytes = std::fs::read(path).map_err(|error| format!("read {}: {error}", path.display()))?;
    if (bytes.len() as u64) < MIN_FILE_BYTES {
        return Err(format!("{} is too small to be a GGUF model", path.display()));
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
        return Err(format!("{} download was too small ({} bytes)", file.id, bytes.len()));
    }
    let tmp = dest.with_extension("gguf.part");
    std::fs::write(&tmp, &bytes).map_err(|error| format!("write {}: {error}", tmp.display()))?;
    std::fs::rename(&tmp, dest)
        .map_err(|error| format!("install {}: {error}", dest.display()))?;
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
