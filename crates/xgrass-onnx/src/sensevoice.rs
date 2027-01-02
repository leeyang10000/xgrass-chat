//! FunASR SenseVoice-Small ONNX adapter.

use std::path::Path;
use std::sync::Mutex;

use ort::session::builder::SessionBuilder;
use ort::session::Session;
use ort::value::Tensor;

use crate::audio::{decode_wav, resample_linear};
use crate::decode::{ctc_greedy_decode, tokens_to_text, unpack_ctc_logits};
use crate::fbank::compute_fbank;
use crate::frontend::{apply_cmvn, apply_lfr, load_cmvn, Cmvn};
use crate::vad::SileroVad;
use crate::{MAX_AUDIO_SECS, TARGET_SAMPLE_RATE};

const LFR_M: usize = 7;
const LFR_N: usize = 6;
const BLANK_ID: usize = 0;

pub struct SenseVoiceFiles {
    pub main: std::path::PathBuf,
    pub tokens: std::path::PathBuf,
    pub cmvn: std::path::PathBuf,
    pub vad: std::path::PathBuf,
    pub config: Option<std::path::PathBuf>,
    pub bpe: Option<std::path::PathBuf>,
}

pub struct SenseVoiceModel {
    session: Mutex<Session>,
    vad: SileroVad,
    tokens: Vec<String>,
    cmvn: Cmvn,
    lfr_m: usize,
    lfr_n: usize,
    speech_name: String,
    lengths_name: String,
    language_name: String,
    textnorm_name: String,
}

impl SenseVoiceModel {
    pub fn load(files: &SenseVoiceFiles) -> Result<Self, String> {
        for (label, path) in [
            ("main", files.main.as_path()),
            ("tokens", files.tokens.as_path()),
            ("cmvn", files.cmvn.as_path()),
            ("vad", files.vad.as_path()),
        ] {
            if !path.is_file() {
                return Err(format!("{label} file is missing: {}", path.display()));
            }
        }
        let mut lfr_m = LFR_M;
        let mut lfr_n = LFR_N;
        if let Some(config) = files.config.as_ref() {
            if let Ok(text) = std::fs::read_to_string(config) {
                if let Some(value) = yaml_int(&text, "lfr_m") {
                    lfr_m = value.max(1);
                }
                if let Some(value) = yaml_int(&text, "lfr_n") {
                    lfr_n = value.max(1);
                }
            }
        }
        let cmvn_text = std::fs::read_to_string(&files.cmvn)
            .map_err(|error| format!("read am.mvn: {error}"))?;
        let cmvn = load_cmvn(&cmvn_text)?;
        let tokens = load_tokens(&files.tokens)?;
        let session = load_onnx_session(&files.main)?;
        let vad = SileroVad::load(&files.vad)?;
        let names: Vec<String> = session
            .inputs
            .iter()
            .map(|input| input.name.clone())
            .collect();
        let speech_name = pick_name(&names, &["speech", "feats", "x"])
            .unwrap_or_else(|| names.first().cloned().unwrap_or_else(|| "speech".into()));
        let lengths_name = pick_name(&names, &["length", "speech_lengths", "x_length"])
            .unwrap_or_else(|| "speech_lengths".into());
        let language_name =
            pick_name(&names, &["language", "lang"]).unwrap_or_else(|| "language".into());
        let textnorm_name = pick_name(&names, &["textnorm", "text_norm", "text-norm"])
            .unwrap_or_else(|| "textnorm".into());
        tracing::info!(
            graph = %files.main.display(),
            inputs = ?names,
            backend = crate::preferred_backend(),
            "loaded SenseVoice ONNX session"
        );
        let _ = files.bpe.as_ref();
        Ok(Self {
            session: Mutex::new(session),
            vad,
            tokens,
            cmvn,
            lfr_m,
            lfr_n,
            speech_name,
            lengths_name,
            language_name,
            textnorm_name,
        })
    }

    pub fn vad(&self) -> &SileroVad {
        &self.vad
    }

    pub fn transcribe(
        &self,
        samples: &[f32],
        sample_rate: u32,
        language: &str,
        text_norm: &str,
    ) -> Result<crate::Transcript, String> {
        let language_id = language_id(language)?;
        let textnorm_id = textnorm_id(text_norm)?;
        let pcm = resample_linear(samples, sample_rate, TARGET_SAMPLE_RATE);
        let max_samples = TARGET_SAMPLE_RATE as usize * MAX_AUDIO_SECS as usize;
        if pcm.len() > max_samples {
            return Err(format!(
                "audio exceeds {MAX_AUDIO_SECS} seconds ({:.1}s)",
                pcm.len() as f32 / TARGET_SAMPLE_RATE as f32
            ));
        }
        if pcm.is_empty() {
            return Ok(crate::Transcript {
                text: String::new(),
                language: language.to_string(),
                duration_ms: 0,
            });
        }
        let duration_ms =
            ((pcm.len() as f64) * 1000.0 / f64::from(TARGET_SAMPLE_RATE)).round() as u64;
        // FunASR fbank expects int16-scale floats.
        let scaled: Vec<f32> = pcm.iter().map(|s| s * 32768.0).collect();
        let fbank = compute_fbank(&scaled);
        if fbank.is_empty() {
            return Ok(crate::Transcript {
                text: String::new(),
                language: language.to_string(),
                duration_ms,
            });
        }
        let mut feats = apply_lfr(&fbank, self.lfr_m, self.lfr_n);
        apply_cmvn(&mut feats, &self.cmvn);
        let time = feats.len();
        let dim = feats.first().map(|row| row.len()).unwrap_or(0);
        if time == 0 || dim == 0 {
            return Ok(crate::Transcript {
                text: String::new(),
                language: language.to_string(),
                duration_ms,
            });
        }
        let mut flat = Vec::with_capacity(time * dim);
        for row in &feats {
            if row.len() != dim {
                return Err("feature rows have inconsistent width".into());
            }
            flat.extend_from_slice(row);
        }
        let (logits, logit_time, vocab) =
            self.forward(&flat, time, dim, language_id, textnorm_id)?;
        let ids = ctc_greedy_decode(&logits, logit_time, vocab, BLANK_ID);
        let text = tokens_to_text(&ids, &self.tokens);
        Ok(crate::Transcript {
            text,
            language: language.to_string(),
            duration_ms,
        })
    }

    fn forward(
        &self,
        feats: &[f32],
        time: usize,
        dim: usize,
        language: i32,
        textnorm: i32,
    ) -> Result<(Vec<f32>, usize, usize), String> {
        let speech = Tensor::from_array(([1usize, time, dim], feats.to_vec()))
            .map_err(|error| format!("speech tensor: {error}"))?;
        let lengths = Tensor::from_array(([1usize], vec![time as i32]))
            .map_err(|error| format!("length tensor: {error}"))?;
        let language_t = Tensor::from_array(([1usize], vec![language]))
            .map_err(|error| format!("language tensor: {error}"))?;
        let textnorm_t = Tensor::from_array(([1usize], vec![textnorm]))
            .map_err(|error| format!("textnorm tensor: {error}"))?;
        let mut session = self
            .session
            .lock()
            .map_err(|_| "onnx session lock was poisoned".to_string())?;
        let outputs = session
            .run(ort::inputs![
                self.speech_name.as_str() => speech,
                self.lengths_name.as_str() => lengths,
                self.language_name.as_str() => language_t,
                self.textnorm_name.as_str() => textnorm_t,
            ])
            .map_err(|error| format!("onnx run: {error}"))?;
        if outputs.len() == 0 {
            return Err("onnx session returned no outputs".into());
        }
        let (shape, data) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|error| format!("read logits: {error}"))?;
        tracing::debug!(
            input_time = time,
            logits_shape = ?shape,
            vocab = self.tokens.len(),
            "sensevoice logits"
        );
        unpack_ctc_logits(shape, data, self.tokens.len())
    }
}

fn load_onnx_session(path: &Path) -> Result<Session, String> {
    let builder = Session::builder()
        .map_err(|error| format!("onnx session builder: {error}"))?
        .with_intra_threads(2)
        .map_err(|error| format!("onnx intra threads: {error}"))?;
    let builder = register_coreml(builder, path)?;
    builder
        .commit_from_file(path)
        .map_err(|error| format!("load onnx graph: {error}"))
}

#[cfg(target_vendor = "apple")]
fn register_coreml(builder: SessionBuilder, model: &Path) -> Result<SessionBuilder, String> {
    use ort::execution_providers::coreml::{CoreMLComputeUnits, CoreMLExecutionProvider};

    let mut ep = CoreMLExecutionProvider::default()
        .with_compute_units(CoreMLComputeUnits::CPUAndNeuralEngine)
        .with_subgraphs(true);
    if let Some(parent) = model.parent() {
        ep = ep.with_model_cache_dir(parent.join("coreml-cache").display().to_string());
    }
    builder
        .with_execution_providers([ep.build()])
        .map_err(|error| format!("onnx coreml ep: {error}"))
}

#[cfg(not(target_vendor = "apple"))]
fn register_coreml(builder: SessionBuilder, _model: &Path) -> Result<SessionBuilder, String> {
    Ok(builder)
}

pub fn audio_from_request(
    wav: Option<&[u8]>,
    pcm: Option<&[f32]>,
    pcm_rate: Option<u32>,
) -> Result<(Vec<f32>, u32), String> {
    if let Some(wav) = wav {
        return decode_wav(wav);
    }
    if let Some(pcm) = pcm {
        let rate = pcm_rate.unwrap_or(TARGET_SAMPLE_RATE);
        return Ok((pcm.to_vec(), rate.max(1)));
    }
    Err("wavBase64 or pcmBase64 is required".into())
}

fn load_tokens(path: &Path) -> Result<Vec<String>, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("read tokens.json: {error}"))?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| format!("parse tokens.json: {error}"))?;
    match value {
        serde_json::Value::Array(items) => items
            .into_iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| "tokens.json array entries must be strings".to_string())
            })
            .collect(),
        serde_json::Value::Object(map) => {
            let mut pairs: Vec<(usize, String)> = Vec::new();
            for (key, value) in map {
                let id = key
                    .parse::<usize>()
                    .map_err(|_| format!("tokens.json key {key:?} is not an id"))?;
                let token = value
                    .as_str()
                    .ok_or_else(|| format!("tokens.json value for {key} is not a string"))?
                    .to_string();
                pairs.push((id, token));
            }
            pairs.sort_by_key(|(id, _)| *id);
            let mut tokens = Vec::new();
            for (id, token) in pairs {
                while tokens.len() < id {
                    tokens.push(String::new());
                }
                if tokens.len() == id {
                    tokens.push(token);
                } else {
                    tokens[id] = token;
                }
            }
            Ok(tokens)
        }
        _ => Err("tokens.json must be an array or object".into()),
    }
}

fn pick_name(names: &[String], hints: &[&str]) -> Option<String> {
    for hint in hints {
        if let Some(found) = names.iter().find(|name| {
            name.eq_ignore_ascii_case(hint) || name.to_ascii_lowercase().contains(hint)
        }) {
            return Some(found.clone());
        }
    }
    None
}

fn yaml_int(text: &str, key: &str) -> Option<usize> {
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix(key) {
            let rest = rest.trim().trim_start_matches(':').trim();
            if let Ok(value) = rest.parse::<usize>() {
                return Some(value);
            }
        }
    }
    None
}

pub fn language_id(language: &str) -> Result<i32, String> {
    match language.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => Ok(0),
        "zh" | "zh-cn" | "chinese" => Ok(3),
        "en" | "english" => Ok(4),
        "yue" | "cantonese" | "zh-yue" => Ok(7),
        "ja" | "jp" | "japanese" => Ok(11),
        "ko" | "korean" => Ok(12),
        "nospeech" => Ok(13),
        other => Err(format!("unsupported ASR language {other:?}")),
    }
}

pub fn textnorm_id(text_norm: &str) -> Result<i32, String> {
    match text_norm.trim().to_ascii_lowercase().as_str() {
        "" | "withitn" | "itn" | "true" => Ok(14),
        "woitn" | "noitn" | "false" => Ok(15),
        other => Err(format!("unsupported textNorm {other:?}")),
    }
}

pub fn normalize_language(language: Option<&str>) -> String {
    match language.map(str::trim).filter(|v| !v.is_empty()) {
        Some(value) => value.to_ascii_lowercase(),
        None => "auto".into(),
    }
}

pub fn normalize_text_norm(text_norm: Option<&str>) -> String {
    match text_norm.map(str::trim).filter(|v| !v.is_empty()) {
        Some(value) => value.to_ascii_lowercase(),
        None => "withitn".into(),
    }
}

#[cfg(test)]
mod live_tests {
    use super::{SenseVoiceFiles, SenseVoiceModel};
    use std::path::PathBuf;
    use std::process::Command;

    fn installed_files() -> Option<SenseVoiceFiles> {
        let home = std::env::var_os("HOME")?;
        let dir = PathBuf::from(home)
            .join(".xgrass-chat/apps/local-models/data/models/sensevoice-small-069b2afd73/files");
        let main = ["model_quant.onnx", "model.onnx"]
            .into_iter()
            .map(|name| dir.join(name))
            .find(|path| path.is_file())?;
        let tokens = dir.join("tokens.json");
        let cmvn = dir.join("am.mvn");
        if !tokens.is_file() || !cmvn.is_file() {
            return None;
        }
        let vad = ["src/silero_vad/data/silero_vad.onnx", "silero_vad.onnx"]
            .into_iter()
            .map(|name| dir.join(name))
            .find(|path| path.is_file())?;
        Some(SenseVoiceFiles {
            main,
            tokens,
            cmvn,
            vad,
            config: Some(dir.join("config.yaml")).filter(|path| path.is_file()),
            bpe: None,
        })
    }

    #[test]
    #[ignore]
    fn transcribe_installed_sensevoice() {
        let files = installed_files().expect("SenseVoice files should be installed");
        let aiff = std::env::temp_dir().join("xgrass-sensevoice-live.aiff");
        let wav = std::env::temp_dir().join("xgrass-sensevoice-live.wav");
        let spoken = "hello world";
        let say = Command::new("say")
            .args(["-o", aiff.to_str().unwrap(), spoken])
            .status()
            .expect("say");
        assert!(say.success(), "say failed");
        let convert = Command::new("afconvert")
            .args([
                "-f",
                "WAVE",
                "-d",
                "LEI16@16000",
                aiff.to_str().unwrap(),
                wav.to_str().unwrap(),
            ])
            .status()
            .expect("afconvert");
        assert!(convert.success(), "afconvert failed");
        let bytes = std::fs::read(&wav).expect("read wav");
        let (samples, rate) = crate::audio::decode_wav(&bytes).expect("decode wav");
        let model = SenseVoiceModel::load(&files).expect("load SenseVoice");
        let out = model
            .transcribe(&samples, rate, "en", "withitn")
            .expect("transcribe");
        eprintln!(
            "live asr text={:?} duration_ms={} samples={}",
            out.text,
            out.duration_ms,
            samples.len()
        );
        assert!(
            out.text.to_ascii_lowercase().contains("hello")
                || out.text.to_ascii_lowercase().contains("world"),
            "unexpected transcript: {:?}",
            out.text
        );
    }
}
