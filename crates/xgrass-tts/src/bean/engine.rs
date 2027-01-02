//! Load 芝麻 / 绿豆 WASM + weights and turn Chinese text into 24 kHz WAV.

use std::path::{Path, PathBuf};

use super::wasm::WasmMod;
use crate::engine::{speech_from_pcm, FileStatus, Speech, Status, VoiceStatus};
use crate::mix::Mix;

pub const SAMPLE_RATE: u32 = 24_000;
const HOP: usize = 256;
const GAP: usize = ((SAMPLE_RATE as f32) * crate::SENTENCE_GAP_SECS) as usize;
const MAX_TEXT_CHARS: usize = 8_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Zhima,
    Lvdou,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Zhima => "zhima-tts",
            Self::Lvdou => "lvdou-tts",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "zhima-tts" | "zhima" => Some(Self::Zhima),
            "lvdou-tts" | "lvdou" => Some(Self::Lvdou),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Voice {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub gender: &'static str,
    pub pitch: f32,
    pub range: f32,
    pub tract: f32,
    pub speed: f32,
    pub cord: f32,
    pub air: f32,
    pub shake: f32,
}

pub const ZHIMA_VOICES: &[Voice] = &[Voice {
    id: "zhima",
    name_zh: "芝麻",
    name_en: "Zhima",
    gender: "female",
    pitch: 0.0,
    range: 1.0,
    tract: 1.0,
    speed: 1.0,
    cord: 1.0,
    air: 1.0,
    shake: 0.0,
}];

pub const LVDOU_VOICES: &[Voice] = &[
    voice("lvdou", "绿豆", "Lvdou", "female", 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0),
    voice("robot", "机器人", "Robot", "neutral", 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0),
    voice(
        "child",
        "小朋友",
        "Child",
        "child",
        6.5,
        1.0,
        1.2,
        1.0,
        1.0,
        1.0,
        0.0,
    ),
    voice(
        "uncle", "大叔", "Uncle", "male", -10.0, 1.0, 0.84, 1.0, 1.0, 1.0, 0.0,
    ),
    voice(
        "elf", "小精灵", "Elf", "female", 12.0, 1.0, 1.38, 1.2, 1.0, 1.0, 0.0,
    ),
    voice(
        "drama", "戏精", "Drama", "female", 1.0, 2.0, 1.0, 0.95, 1.0, 1.0, 0.0,
    ),
    voice(
        "cold", "冻僵了", "Cold", "neutral", 2.0, 1.0, 1.0, 0.9, 1.0, 1.6, 1.6,
    ),
    voice(
        "crowd", "一群绿豆", "Crowd", "neutral", 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0,
    ),
];

const fn voice(
    id: &'static str,
    name_zh: &'static str,
    name_en: &'static str,
    gender: &'static str,
    pitch: f32,
    range: f32,
    tract: f32,
    speed: f32,
    cord: f32,
    air: f32,
    shake: f32,
) -> Voice {
    Voice {
        id,
        name_zh,
        name_en,
        gender,
        pitch,
        range,
        tract,
        speed,
        cord,
        air,
        shake,
    }
}

pub const DEFAULT_VOICES: &[Voice] = ZHIMA_VOICES;

#[derive(Debug, Clone)]
pub struct LoadPaths {
    pub model_id: String,
    pub kind: Kind,
    pub tts_wasm: PathBuf,
    pub g2p_wasm: PathBuf,
    pub g2p: PathBuf,
    pub voice: PathBuf,
}

struct Loaded {
    kind: Kind,
    g2p: WasmMod,
    tts: WasmMod,
}

pub struct Engine {
    loaded: Option<Loaded>,
    loaded_id: Option<String>,
    kind: Kind,
    files: Vec<(String, PathBuf)>,
}

impl Engine {
    pub fn new(kind: Kind) -> Self {
        Self {
            loaded: None,
            loaded_id: None,
            kind,
            files: Vec::new(),
        }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn load_from(&mut self, paths: LoadPaths) -> Result<(), String> {
        let g2p_bytes = read_file(&paths.g2p)?;
        let voice_bytes = read_file(&paths.voice)?;
        let mut g2p = WasmMod::from_file(&paths.g2p_wasm)?;
        g2p.load_blob("g2p_load", &g2p_bytes)?;
        let mut tts = WasmMod::from_file(&paths.tts_wasm)?;
        tts.load_blob("tts_load", &voice_bytes)?;
        self.kind = paths.kind;
        self.files = vec![
            ("ttsWasm".into(), paths.tts_wasm),
            ("g2pWasm".into(), paths.g2p_wasm),
            ("g2p".into(), paths.g2p),
            ("voice".into(), paths.voice),
        ];
        self.loaded_id = Some(paths.model_id);
        self.loaded = Some(Loaded {
            kind: paths.kind,
            g2p,
            tts,
        });
        Ok(())
    }

    pub fn unload(&mut self) {
        self.loaded = None;
        self.loaded_id = None;
        self.files.clear();
    }

    pub fn status(&self) -> Status {
        let voices = voices_for(self.kind)
            .iter()
            .map(|voice| VoiceStatus {
                id: voice.id.to_string(),
                name_zh: voice.name_zh.to_string(),
                name_en: voice.name_en.to_string(),
                gender: voice.gender.to_string(),
                ready: self.loaded.is_some(),
            })
            .collect();
        let files = self
            .files
            .iter()
            .map(|(id, path)| {
                let bytes = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
                FileStatus {
                    id: id.clone(),
                    kind: id.clone(),
                    present: path.is_file() && bytes > 0,
                    bytes,
                }
            })
            .collect();
        Status {
            ready: self.loaded.is_some(),
            loaded: self.loaded.is_some(),
            model_id: self.loaded_id.clone(),
            default_voice: default_voice(self.kind).id.to_string(),
            voices,
            files,
        }
    }

    pub fn speak(&mut self, text: &str, voice: Option<&str>) -> Result<Speech, String> {
        self.speak_with(text, voice, None)
    }

    pub fn speak_with(
        &mut self,
        text: &str,
        voice: Option<&str>,
        mix: Option<&Mix>,
    ) -> Result<Speech, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("text is required".into());
        }
        if text.chars().count() > MAX_TEXT_CHARS {
            return Err(format!("text exceeds {MAX_TEXT_CHARS} characters"));
        }
        let chosen = normalize_voice(self.kind, voice).to_string();
        let pcm = {
            let loaded = self
                .loaded
                .as_mut()
                .ok_or_else(|| "Start zhima-tts or lvdou-tts in Local Models first".to_string())?;
            match loaded.kind {
                Kind::Zhima => synth_zhima(loaded, text)?,
                Kind::Lvdou => {
                    let params = mix
                        .map(|item| overlay_mix(voice_by_id(Kind::Lvdou, &chosen), item))
                        .unwrap_or_else(|| *voice_by_id(Kind::Lvdou, &chosen));
                    synth_lvdou(loaded, text, &params)?
                }
            }
        };
        if pcm.is_empty() {
            return Err("text produced no audio".into());
        }
        let pcm = match mix {
            Some(mix) => mix.process(pcm, SAMPLE_RATE, self.kind == Kind::Lvdou),
            None => pcm,
        };
        Ok(speech_from_pcm(&pcm, SAMPLE_RATE, chosen))
    }
}

fn synth_zhima(loaded: &mut Loaded, text: &str) -> Result<Vec<f32>, String> {
    let mut pcm = Vec::new();
    for sentence in split_sentences(text) {
        let reading = to_reading(&mut loaded.g2p, sentence)?;
        if reading.is_empty() {
            continue;
        }
        let ptr = loaded.tts.pass_text(&reading)?;
        let n = loaded.tts.call1_i32("tts_synth", ptr)?;
        if n <= 0 {
            continue;
        }
        let samples = loaded.tts.call0_i32("tts_pcm_ptr")?;
        let chunk = loaded.tts.read_f32s(samples, n as usize)?;
        if !pcm.is_empty() {
            pcm.extend(std::iter::repeat_n(0.0, GAP));
        }
        pcm.extend(chunk);
    }
    Ok(pcm)
}

fn synth_lvdou(loaded: &mut Loaded, text: &str, voice: &Voice) -> Result<Vec<f32>, String> {
    let mut pcm = Vec::new();
    for sentence in split_sentences(text) {
        let reading = to_reading(&mut loaded.g2p, sentence)?;
        if reading.is_empty() || !reading.bytes().any(|b| b.is_ascii_alphabetic()) {
            continue;
        }
        let Some(chunk) = say_one(&mut loaded.tts, &reading, voice)? else {
            continue;
        };
        if !pcm.is_empty() {
            pcm.extend(std::iter::repeat_n(0.0, GAP));
        }
        pcm.extend(chunk);
    }
    Ok(pcm)
}

fn say_one(tts: &mut WasmMod, pinyin: &str, voice: &Voice) -> Result<Option<Vec<f32>>, String> {
    let ptr = tts.pass_text(pinyin)?;
    let len = tts.call_i32_f32("tts_plan", ptr, voice.speed)?;
    if len <= 0 {
        return Ok(None);
    }
    let frames = tts.call0_i32("tts_pitch")?;
    if frames <= 0 {
        return Ok(None);
    }
    let lf0_ptr = tts.call1_i32("tts_ptr", 3)?;
    let tract_ptr = tts.call1_i32("tts_ptr", 5)?;
    let t = frames as usize;
    let mut lf0 = tts.read_f32s(lf0_ptr, t)?;
    let mut tract = tts.read_f32s(tract_ptr, t)?;
    apply_tune(&mut lf0, &mut tract, voice);
    tts.write_f32s(lf0_ptr, &lf0)?;
    tts.write_f32s(tract_ptr, &tract)?;
    let n = tts.call1_i32("tts_render", 1)?;
    if n <= 0 {
        return Ok(None);
    }
    let h_ptr = tts.call1_i32("tts_ptr", 7)?;
    let n_ptr = tts.call1_i32("tts_ptr", 8)?;
    let h = tts.read_f32s(h_ptr, n as usize)?;
    let noise = tts.read_f32s(n_ptr, n as usize)?;
    Ok(Some(mixdown(&h, &noise, voice.cord, voice.air)))
}

fn to_reading(g2p: &mut WasmMod, text: &str) -> Result<String, String> {
    let ptr = g2p.pass_text(text)?;
    let len = g2p.call1_i32("g2p_convert", ptr)?;
    if len <= 0 {
        return Ok(if looks_like_pinyin(text) {
            text.trim().to_string()
        } else {
            String::new()
        });
    }
    let out_ptr = g2p.call0_i32("g2p_out_ptr")?;
    let bytes = g2p.read_bytes(out_ptr, len as usize)?;
    Ok(String::from_utf8_lossy(&bytes).trim().to_string())
}

fn looks_like_pinyin(text: &str) -> bool {
    text.bytes().any(|b| b.is_ascii_alphabetic())
}

fn split_sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    for (idx, ch) in text.char_indices() {
        if matches!(ch, '。' | '！' | '？' | '!' | '?' | '\n') {
            let end = idx + ch.len_utf8();
            let piece = text[start..end].trim();
            if !piece.is_empty() {
                out.push(piece);
            }
            start = end;
        }
    }
    let tail = text[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    if out.is_empty() && !text.trim().is_empty() {
        out.push(text.trim());
    }
    out
}

fn apply_tune(lf0: &mut [f32], tract: &mut [f32], voice: &Voice) {
    if lf0.is_empty() {
        return;
    }
    let mean = lf0.iter().sum::<f32>() / lf0.len() as f32;
    let fps = SAMPLE_RATE as f32 / HOP as f32;
    let lo = (55.0f32 / 220.0).ln();
    let hi = (1000.0f32 / 220.0).ln();
    let semi = std::f32::consts::LN_2 / 12.0;
    for (t, (pitch, tract_v)) in lf0.iter_mut().zip(tract.iter_mut()).enumerate() {
        let time = t as f32 / fps;
        let wob = voice.shake
            * ((time * 2.0 * std::f32::consts::PI * 8.5).sin()
                + 0.4 * (time * 2.0 * std::f32::consts::PI * 13.1).sin());
        let next = mean + (*pitch - mean) * voice.range + (voice.pitch + wob) * semi;
        *pitch = next.clamp(lo, hi);
        *tract_v = voice.tract;
    }
}

pub fn mixdown(harmonic: &[f32], noise: &[f32], cord: f32, air: f32) -> Vec<f32> {
    let quiet = 0.6 + 0.4 * cord.min(1.0);
    let mut y: Vec<f32> = harmonic
        .iter()
        .zip(noise.iter())
        .map(|(h, n)| h * cord + n * air)
        .collect();
    let mut levels = Vec::new();
    let mut max = 0.0f32;
    for chunk in y.chunks(HOP) {
        if chunk.len() < HOP {
            break;
        }
        let energy = chunk.iter().map(|v| v * v).sum::<f32>() / HOP as f32;
        levels.push(energy);
        max = max.max(energy);
    }
    let on: Vec<f32> = levels
        .iter()
        .copied()
        .filter(|value| *value > max * 0.01)
        .collect();
    let mean = on.iter().sum::<f32>() / on.len().max(1) as f32;
    let rms = mean.max(0.0).sqrt();
    let gain = if rms > 1e-5 { 0.17 * quiet / rms } else { 0.0 };
    for sample in &mut y {
        *sample = (*sample * gain).tanh();
    }
    y
}

fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|error| format!("read {}: {error}", path.display()))
}

pub fn voices_for(kind: Kind) -> &'static [Voice] {
    match kind {
        Kind::Zhima => ZHIMA_VOICES,
        Kind::Lvdou => LVDOU_VOICES,
    }
}

pub fn default_voice(kind: Kind) -> &'static Voice {
    &voices_for(kind)[0]
}

pub fn voice_by_id(kind: Kind, id: &str) -> &'static Voice {
    let id = id.trim();
    voices_for(kind)
        .iter()
        .find(|voice| voice.id == id)
        .unwrap_or_else(|| default_voice(kind))
}

pub fn normalize_voice(kind: Kind, id: Option<&str>) -> &'static str {
    match id.map(str::trim).filter(|value| !value.is_empty()) {
        Some(id) if voices_for(kind).iter().any(|voice| voice.id == id) => {
            voices_for(kind)
                .iter()
                .find(|voice| voice.id == id)
                .unwrap()
                .id
        }
        _ => default_voice(kind).id,
    }
}

pub fn mix_for_voice(id: &str) -> Mix {
    let mut mix = Mix::plain();
    if let Some(voice) = find_voice(id) {
        mix.pitch = voice.pitch;
        mix.range = voice.range;
        mix.tract = voice.tract;
        mix.speed = voice.speed;
        mix.cord = voice.cord;
        mix.air = voice.air;
        mix.shake = voice.shake;
    }
    if id.trim() == "crowd" {
        mix.crowd = 12;
    }
    mix.clamp()
}

fn overlay_mix(base: &Voice, mix: &Mix) -> Voice {
    Voice {
        id: base.id,
        name_zh: base.name_zh,
        name_en: base.name_en,
        gender: base.gender,
        pitch: mix.pitch,
        range: mix.range,
        tract: mix.tract,
        speed: mix.speed,
        cord: mix.cord,
        air: mix.air,
        shake: mix.shake,
    }
}

pub fn find_voice(id: &str) -> Option<&'static Voice> {
    let id = id.trim();
    ZHIMA_VOICES
        .iter()
        .chain(LVDOU_VOICES.iter())
        .find(|voice| voice.id == id)
}

pub fn describe_voices(kind: Kind) -> Vec<serde_json::Value> {
    voices_for(kind)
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

#[cfg(test)]
mod tests {
    use super::{mixdown, split_sentences, Kind};

    #[test]
    fn mixdown_is_finite_and_bounded() {
        let h = vec![0.8f32; 512];
        let n = vec![0.1f32; 512];
        let out = mixdown(&h, &n, 1.0, 1.0);
        assert_eq!(out.len(), 512);
        assert!(out.iter().all(|v| v.is_finite() && *v >= -1.0 && *v <= 1.0));
    }

    #[test]
    fn sentences_split_on_cjk_punct() {
        assert_eq!(
            split_sentences("你好。今天天气真不错！"),
            vec!["你好。", "今天天气真不错！"]
        );
        assert_eq!(Kind::parse("zhima-tts"), Some(Kind::Zhima));
        assert_eq!(Kind::parse("lvdou"), Some(Kind::Lvdou));
        assert_eq!(super::mix_for_voice("robot").range, 0.0);
        assert_eq!(super::mix_for_voice("crowd").crowd, 12);
    }

    #[test]
    fn live_models_synth_hello() {
        use super::{Engine, LoadPaths};
        use std::time::Instant;

        let home = dirs_home();
        let zhima_dir = home.join(".xgrass-chat/apps/local-models/data/models/tts-1833477d3d/files");
        let lvdou_dir = home.join(".xgrass-chat/apps/local-models/data/models/tts-0e7249fe0f/files");
        if !zhima_dir.join("web/zhima_tts.wasm").is_file() {
            return;
        }

        let mut zhima = Engine::new(Kind::Zhima);
        let t0 = Instant::now();
        zhima
            .load_from(LoadPaths {
                model_id: "zhima-tts".into(),
                kind: Kind::Zhima,
                tts_wasm: zhima_dir.join("web/zhima_tts.wasm"),
                g2p_wasm: zhima_dir.join("web/zhima_g2p.wasm"),
                g2p: zhima_dir.join("models/zhima-g2p-10kb.zg2u"),
                voice: zhima_dir.join("models/zhima-voice-2kb.k2fn"),
            })
            .expect("load zhima");
        eprintln!("zhima load {:?}", t0.elapsed());
        let t1 = Instant::now();
        match zhima.speak_with(
            "早上好，今天天气真不错。",
            Some("zhima"),
            Some(&super::Mix::plain()),
        ) {
            Ok(speech) => eprintln!(
                "zhima speak {:?} wav={} duration_ms={}",
                t1.elapsed(),
                speech.wav.len(),
                speech.duration_ms
            ),
            Err(error) => panic!("zhima speak failed after {:?}: {error}", t1.elapsed()),
        }

        if !lvdou_dir.join("web/lvdou.wasm").is_file() {
            return;
        }
        let mut lvdou = Engine::new(Kind::Lvdou);
        let t2 = Instant::now();
        lvdou
            .load_from(LoadPaths {
                model_id: "lvdou-tts".into(),
                kind: Kind::Lvdou,
                tts_wasm: lvdou_dir.join("web/lvdou.wasm"),
                g2p_wasm: lvdou_dir.join("web/g2p.wasm"),
                g2p: lvdou_dir.join("models/zhima-g2p-10kb.zg2u"),
                voice: lvdou_dir.join("models/lvdou-89kb.lvd"),
            })
            .expect("load lvdou");
        eprintln!("lvdou load {:?}", t2.elapsed());
        let t3 = Instant::now();
        match lvdou.speak("早上好，今天天气真不错。", Some("lvdou")) {
            Ok(speech) => eprintln!(
                "lvdou speak {:?} wav={} duration_ms={}",
                t3.elapsed(),
                speech.wav.len(),
                speech.duration_ms
            ),
            Err(error) => panic!("lvdou speak failed after {:?}: {error}", t3.elapsed()),
        }
    }

    fn dirs_home() -> std::path::PathBuf {
        std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .expect("HOME")
    }
}
