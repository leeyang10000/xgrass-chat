//! Pressure-triggered context compaction, aligned with DeepSeek Harness
//! `compaction-basic`.
//!
//! The engine never deletes history: it prunes oversized tool results in place
//! and replaces an older balanced surface span with one LLM-written checkpoint
//! user message. `Session::derive_messages` then automatically sends the
//! checkpoint plus the retained tail.

pub mod engine;
pub mod pruner;
pub mod region;
pub mod spec;
pub mod summarizer;

pub use engine::{CompactionEngine, CompactionOutcome};
pub use region::{measure, Range};
pub use spec::{resolve_compact_spec, CompactSpec};
pub use summarizer::summary_body;
