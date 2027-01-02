//! Hugging Face file list for the bundled mili-tts v0.3.0 bilingual trunk.

use std::path::{Path, PathBuf};

/// Default Hugging Face model repo.
pub const HF_REPO: &str = "kevinzhow/mili-tts";
const HF_REVISION: &str = "main";

/// One downloadable GGUF used by the host engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelFile {
    pub id: &'static str,
    pub relative: &'static str,
    pub kind: ModelKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelKind {
    Trunk,
    Yomi,
    Voice,
}

/// Built-in voice adapters (FiLM, ~126 KiB each).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Voice {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub gender: &'static str,
}

pub const DEFAULT_VOICE: &str = "suqing";

pub const VOICES: &[Voice] = &[
    Voice {
        id: "suqing",
        name_zh: "苏晴",
        name_en: "Suqing",
        gender: "female",
    },
    Voice {
        id: "linxi",
        name_zh: "林溪",
        name_en: "Linxi",
        gender: "female",
    },
    Voice {
        id: "luchuan",
        name_zh: "陆川",
        name_en: "Luchuan",
        gender: "male",
    },
];

pub const TRUNK: ModelFile = ModelFile {
    id: "trunk",
    relative: "mili-tts-zh-en/mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf",
    kind: ModelKind::Trunk,
};

pub const YOMI: ModelFile = ModelFile {
    id: "yomi",
    relative: "mili-yomi-zh/mili-yomi-zh-q8_0.gguf",
    kind: ModelKind::Yomi,
};

const SUQING: ModelFile = ModelFile {
    id: "suqing",
    relative: "mili-tts-zh-en/mili-tts-zh-en-v0.3.0-suqing-pn1p0-q8_0.film.gguf",
    kind: ModelKind::Voice,
};
const LINXI: ModelFile = ModelFile {
    id: "linxi",
    relative: "mili-tts-zh-en/mili-tts-zh-en-v0.3.0-linxi-pn1p0-q8_0.film.gguf",
    kind: ModelKind::Voice,
};
const LUCHUAN: ModelFile = ModelFile {
    id: "luchuan",
    relative: "mili-tts-zh-en/mili-tts-zh-en-v0.3.0-luchuan-pn1p0-q8_0.film.gguf",
    kind: ModelKind::Voice,
};

/// Every GGUF the engine needs on disk (trunk + yomi + three voices).
pub fn required_files() -> &'static [ModelFile] {
    &[TRUNK, YOMI, SUQING, LINXI, LUCHUAN]
}

pub fn voice_by_id(id: &str) -> Option<&'static Voice> {
    let id = id.trim();
    VOICES.iter().find(|voice| voice.id == id)
}

pub fn normalize_voice(id: Option<&str>) -> &'static str {
    match id.map(str::trim).filter(|value| !value.is_empty()) {
        Some(id) if voice_by_id(id).is_some() => {
            VOICES.iter().find(|voice| voice.id == id).unwrap().id
        }
        _ => DEFAULT_VOICE,
    }
}

pub fn local_path(cache_dir: &Path, file: &ModelFile) -> PathBuf {
    cache_dir.join(file.relative.replace('/', "_"))
}

pub fn hf_url(file: &ModelFile) -> String {
    let endpoint = std::env::var("HF_ENDPOINT")
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "https://huggingface.co".to_string());
    format!(
        "{endpoint}/{HF_REPO}/resolve/{HF_REVISION}/{}",
        file.relative
    )
}

#[cfg(test)]
mod tests {
    use super::{normalize_voice, DEFAULT_VOICE};

    #[test]
    fn unknown_voice_falls_back_to_suqing() {
        assert_eq!(normalize_voice(None), DEFAULT_VOICE);
        assert_eq!(normalize_voice(Some("")), DEFAULT_VOICE);
        assert_eq!(normalize_voice(Some("nope")), DEFAULT_VOICE);
        assert_eq!(normalize_voice(Some("linxi")), "linxi");
    }
}
