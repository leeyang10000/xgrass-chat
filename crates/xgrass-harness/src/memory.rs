//! Read-only bridge between the harness and the app-owned memory store.
//!
//! The durable records live in `xgrass-core`; the agent only needs the rendered
//! system-prompt section, so it depends on this trait instead of the storage.

/// Rendered memory snapshot used in the system prompt.
pub trait MemorySnapshot: Send + Sync {
    /// Markdown section, or an empty string when there are no memories.
    ///
    /// The agent appends it to a brand-new session's first system head and
    /// swaps the head after each successful compaction.
    fn system_section(&self) -> String;
}
