//! Host-side 芝麻 TTS / 绿豆 TTS: freestanding WASM run in the harness.

mod engine;
mod wasm;

pub use engine::{
    describe_voices, find_voice, mix_for_voice, normalize_voice, voice_by_id, Engine, Kind,
    LoadPaths, Voice, DEFAULT_VOICES, LVDOU_VOICES, ZHIMA_VOICES,
};
