//! Pressure-triggered context compaction, aligned with DeepSeek Harness
//! `compaction-basic`.
//!
//! The engine never deletes history: it prunes oversized tool results in place
//! and replaces an older balanced surface span with one LLM-written checkpoint
//! user message. `Session::derive_messages` then automatically sends the
//! checkpoint plus the retained tail.

pub mod archive;
pub mod background;
pub mod engine;
pub mod forget;
pub mod pruner;
pub mod region;
pub mod route;
pub mod snapshot;
pub mod spec;
pub mod summarizer;

pub use archive::{build_archive, CompactionArchive, CompactionArchiver};
pub use background::{
    compute_auto, compute_manual, AutoForgetRequest, BackgroundCompaction, JobProduct,
    ManualCompactRequest, ReadyCompaction,
};
pub use engine::{
    apply_checkpoint, model_checkpoint_commit, CheckpointCommit, CompactionEngine,
    CompactionOutcome,
};
pub use forget::{
    apply_forgetting, build_local_index, last_complete_human_turn_end_ms, plan_forgetting,
    AppliedForget, ForgetArchive, ForgetHints, ForgetPlan, ForgetPolicy, ForgetTrigger, LocalIndex,
    PruneOp, INDEX_TOKEN_BUDGET, LOCAL_STRATEGY,
};
pub use region::{
    measure, pressure_fold_worthwhile, select_compactable_range, select_manual_range, Range,
    MIN_PRESSURE_FOLD_TOKENS,
};
pub use route::{answered_route, AnsweredRoute, SummaryRoute, SummaryRouteResolver};
pub use snapshot::SessionSnapshot;
pub use spec::{resolve_compact_spec, CompactSpec};
pub use summarizer::summary_body;
