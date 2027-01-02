//! In-process ONNX Runtime for the Xgrass host.
//!
//! The crate does not download models. Local Models resolves files, then the
//! host loads a family-specific session (`sensevoice` in v1) and runs it.

mod audio;
mod decode;
mod engine;
mod fbank;
mod frontend;
mod sensevoice;

pub use audio::{decode_wav, encode_pcm16_wav, pcm_f32_from_i16, resample_linear};
pub use decode::{ctc_greedy_decode, strip_sensevoice_tags};
pub use engine::{Engine, Family, LoadSpec, Mode, SessionInfo, Status, Transcript};
pub use frontend::{apply_cmvn, apply_lfr, load_cmvn, Cmvn};

pub const SENSEVOICE_FAMILY: &str = "sensevoice";
pub const ASR_MODE: &str = "asr";
pub const MAX_AUDIO_SECS: u32 = 60;
pub const TARGET_SAMPLE_RATE: u32 = 16_000;
