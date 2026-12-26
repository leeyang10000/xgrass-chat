//! Read-only committed-log snapshot used by background compaction.
//!
//! The background worker never takes the session write lease. It loads the
//! committed JSONL (torn final frames are ignored) and replays the surface in
//! memory; the chat writer later verifies and commits the prepared result.

use serde_json::Value;

use crate::llm::{ContentBlock, Message, ToolSchema};
use crate::session::{
    read_session_events, replay_surface, Session, SessionError, SessionEvent, SessionHeader,
    SessionStoreConfig,
};

use super::region::{self, Measurement, Range};

/// One consistent view of a session's committed events and surface.
#[derive(Clone, Debug)]
pub struct SessionSnapshot {
    pub header: SessionHeader,
    pub events: Vec<SessionEvent>,
    pub surface: Vec<u64>,
}

impl SessionSnapshot {
    /// Rebuild a snapshot from loaded events.
    pub fn from_events(
        header: SessionHeader,
        events: Vec<SessionEvent>,
    ) -> Result<Self, SessionError> {
        let surface = replay_surface(&events)?;
        Ok(Self {
            header,
            events,
            surface,
        })
    }

    /// Load a session without acquiring its write lease.
    pub fn load(
        config: &SessionStoreConfig,
        cwd: Option<&str>,
        id: &str,
    ) -> Result<Self, SessionError> {
        let (header, events) = read_session_events(config, cwd, id)?;
        Self::from_events(header, events)
    }

    /// Clone a live session's committed state (tests and foreground use only).
    pub fn from_session(session: &Session) -> Self {
        Self {
            header: session.header().clone(),
            events: session.events().to_vec(),
            surface: session.surface().to_vec(),
        }
    }

    pub fn session_id(&self) -> &str {
        &self.header.id
    }

    pub fn cwd(&self) -> Option<&str> {
        self.header.cwd.as_deref()
    }

    pub fn event(&self, seq: u64) -> Option<&SessionEvent> {
        self.events.get(seq as usize)
    }

    /// Heuristic request pressure for this snapshot.
    pub fn measure(&self, system_prompt: &str, tools: &[ToolSchema]) -> Measurement {
        region::measure_parts(&self.events, &self.surface, system_prompt, tools)
    }

    pub fn balanced_before(&self, seq: u64) -> bool {
        region::balanced_before_parts(&self.events, &self.surface, seq)
    }

    pub fn select_compactable_range(
        &self,
        measurement: &Measurement,
        retain_tokens: u64,
    ) -> Option<Range> {
        region::select_compactable_range_parts(
            &self.events,
            &self.surface,
            measurement,
            retain_tokens,
        )
    }

    pub fn select_manual_range(&self, measurement: &Measurement) -> Option<Range> {
        region::select_manual_range_parts(&self.events, &self.surface, measurement)
    }

    /// Replay the logged system head, one shadowed span, and the summarization
    /// directive, matching `CompactionEngine::replay_input`.
    pub fn replay_range_input(&self, range: &Range, system_prompt: &str) -> Vec<Message> {
        let mut messages = Vec::new();
        let system_seq = self.surface.iter().copied().find(|seq| {
            self.events
                .get(*seq as usize)
                .is_some_and(|event| event.kind == "system/message")
        });
        let mut included_system = false;
        if let Some(seq) = system_seq {
            if let Some(event) = self.events.get(seq as usize) {
                if let Some(message) = region::event_message(event) {
                    if message.role() == "system" {
                        messages.push(message);
                        included_system = true;
                    }
                }
            }
        }
        if !included_system && !system_prompt.trim().is_empty() {
            messages.push(Message::system(system_prompt.to_owned()));
        }
        for seq in &range.shadowed {
            if Some(*seq) == system_seq {
                continue;
            }
            let Some(event) = self.events.get(*seq as usize) else {
                continue;
            };
            if let Some(message) = region::event_message(event) {
                messages.push(message);
            }
        }
        messages.push(Message::injected(
            crate::llm::MessageSource::kind("compaction-instruction"),
            vec![ContentBlock::text(
                super::summarizer::COMPACTION_INSTRUCTION,
            )],
        ));
        messages
    }

    /// Number of checkpoint rows represented by a range, matching the
    /// cumulative `compactedCount` convention.
    pub fn compacted_count(&self, range: &Range) -> usize {
        let mut count = range.shadowed.len();
        for seq in &range.shadowed {
            let Some(event) = self.events.get(*seq as usize) else {
                continue;
            };
            let Some(Message::User { source, .. }) = region::event_message(event) else {
                continue;
            };
            if source.kind != "compact-checkpoint" {
                continue;
            }
            let prior = source
                .extra
                .get("compactedCount")
                .and_then(Value::as_u64)
                .unwrap_or(1) as usize;
            count = count.saturating_sub(1).saturating_add(prior);
        }
        count
    }
}
