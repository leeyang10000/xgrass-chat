//! Host-side mili-tts engine: download GGUF weights, phonemize zh/en, synthesize WAV.

mod bilingual;
pub mod catalog;
mod engine;
mod wav;

pub use catalog::{normalize_voice, Voice, DEFAULT_VOICE, HF_REPO, VOICES};
pub use engine::{
    describe_voices, speech_from_pcm, voice_label, Engine, FileStatus, LoadPaths,
    PreparedUtterance, Speech, Status, VoiceStatus,
};
pub use wav::encode_pcm16_wav;
