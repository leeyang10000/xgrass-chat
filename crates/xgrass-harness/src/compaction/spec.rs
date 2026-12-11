//! Token budgets for one routed model, mirroring DSH `resolveCompactSpec`.
//!
//! ```text
//! O = max_tokens (output reservation)
//! B = min(65536, max(4096, (W - O) / 4))    // compaction headroom
//! threshold = min(0.8W, W - O - B)
//! retain    = (W - O) * 0.16
//! ```

/// Hard ceiling on the summarization headroom.
const MAX_HEADROOM: u64 = 65_536;
/// Floor on the summarization headroom, so a small window still leaves a
/// usable checkpoint budget.
const MIN_HEADROOM: u64 = 4_096;
/// Pressure fraction of the whole window.
const THRESHOLD_NUMERATOR: u64 = 4;
const THRESHOLD_DENOMINATOR: u64 = 5;
/// Verbatim recent-tail fraction of the message budget.
const RETAIN_PERCENT: u64 = 16;

/// Resolved pressure and retention budgets for one model capacity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompactSpec {
    /// Effective window `W = min(model window, setting)`.
    pub context_window: u64,
    /// Output tokens one routed request reserves (`O`).
    pub max_tokens: u64,
    /// Summarization headroom (`B`), also the summary call's output cap.
    pub headroom_tokens: u64,
    /// Pressure trigger: compact once the request reaches this many tokens.
    pub threshold_tokens: u64,
    /// Minimum recent tail kept verbatim.
    pub retain_tokens: u64,
    /// Extra summary attempts after the first pressure compaction.
    pub compaction_retries: u32,
    /// Retries allowed after one provider-confirmed context overflow.
    pub max_overflow_retries: u32,
}

/// Resolve budgets for a window and the routed output cap.
pub fn resolve_compact_spec(context_window: u64, max_tokens: Option<u64>) -> CompactSpec {
    let window = context_window.max(1);
    // Never reserve more than half the window for output: a tiny window still
    // needs a positive message budget for compaction to have a trigger.
    let output = max_tokens.unwrap_or(8_192).min(window / 2).max(1);
    let message_budget = window.saturating_sub(output);
    // Headroom is a quarter of the message budget, bounded to a useful range,
    // and never more than half the budget (a small window must keep a trigger).
    let headroom = (message_budget / 4)
        .clamp(MIN_HEADROOM, MAX_HEADROOM)
        .min(message_budget / 2);
    let pressure_budget = message_budget.saturating_sub(headroom);
    let threshold = (window * THRESHOLD_NUMERATOR / THRESHOLD_DENOMINATOR).min(pressure_budget);
    let retain = (message_budget * RETAIN_PERCENT / 100).min(threshold.saturating_sub(1));
    CompactSpec {
        context_window: window,
        max_tokens: output,
        headroom_tokens: headroom,
        threshold_tokens: threshold,
        retain_tokens: retain,
        compaction_retries: 1,
        max_overflow_retries: 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_windows_use_the_eight_tenths_threshold() {
        let spec = resolve_compact_spec(128_000, Some(8_192));
        // (128000 - 8192) / 4 = 29952, so headroom is 29760? No: 29952 < 65536,
        // but it is below the 4096 floor? It is above, so headroom = 29952.
        assert_eq!(spec.headroom_tokens, 29_952);
        assert_eq!(spec.threshold_tokens, 89_856);
        assert_eq!(spec.retain_tokens, 19_169);
        assert!(spec.retain_tokens < spec.threshold_tokens);
    }

    #[test]
    fn a_huge_window_caps_the_headroom() {
        let spec = resolve_compact_spec(1_000_000, Some(32_768));
        assert_eq!(spec.headroom_tokens, MAX_HEADROOM);
        // Both bounds are large; the 0.8W fraction is the smaller one.
        assert_eq!(
            spec.threshold_tokens,
            (1_000_000 * THRESHOLD_NUMERATOR / THRESHOLD_DENOMINATOR)
        );
    }

    #[test]
    fn a_small_window_scales_the_headroom_floor() {
        let spec = resolve_compact_spec(32_000, Some(8_192));
        // message budget 23808 -> /4 = 5952.
        assert_eq!(spec.headroom_tokens, 5_952);
        assert_eq!(spec.threshold_tokens, 17_856);
        assert_eq!(spec.retain_tokens, 3_809);
    }

    #[test]
    fn a_window_smaller_than_output_stays_positive() {
        let spec = resolve_compact_spec(4_000, Some(8_192));
        assert_eq!(spec.context_window, 4_000);
        // Output never takes more than half the window.
        assert_eq!(spec.max_tokens, 2_000);
        assert_eq!(spec.headroom_tokens, 1_000);
        assert_eq!(spec.threshold_tokens, 1_000);
        assert_eq!(spec.retain_tokens, 320);
    }

    #[test]
    fn a_thousand_token_test_window_has_a_positive_trigger() {
        let spec = resolve_compact_spec(1_000, None);
        assert_eq!(spec.max_tokens, 500);
        assert_eq!(spec.threshold_tokens, 250);
        assert!(spec.retain_tokens < spec.threshold_tokens);
    }

    #[test]
    fn absent_output_cap_defaults_to_8192() {
        let spec = resolve_compact_spec(128_000, None);
        assert_eq!(spec.max_tokens, 8_192);
        assert_eq!(spec.retain_tokens, 19_169);
    }
}
