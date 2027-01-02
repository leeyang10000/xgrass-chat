//! Host-side mili-tts engine: download GGUF weights, phonemize zh/en, synthesize WAV.

pub mod bean;
mod bilingual;
pub mod catalog;
mod engine;
pub mod mix;
mod wav;

pub use catalog::{normalize_voice, voice_by_id, Voice, DEFAULT_VOICE, HF_REPO, VOICES};
pub use engine::{
    describe_voices, speech_from_pcm, voice_label, Engine, FileStatus, LoadPaths,
    PreparedUtterance, Speech, Status, VoiceStatus,
};
pub use mix::{Mix, Place};
pub use wav::encode_pcm16_wav;

/// Silence inserted between sentences by every engine.
const SENTENCE_GAP_SECS: f32 = 0.18;
