//! Pure-thinking budget, repetition detector, first-call sampling, and
//! local calibration. Active by default on every chat model; each model
//! keeps its own samples, reference line, and limits.

use std::cell::Cell;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::llm::estimate::{is_cjk, CompletionTokenCounter};
use crate::llm::{codes, ContentBlock, LlmFailure, Message, ModelProfile, ProviderRoute};

/// Cold-start follow-up thinking-only budget (tokens).
pub const COLD_START_FOLLOW_UP: u64 = 16_384;
/// Cold-start first-call thinking-only budget (tokens).
pub const COLD_START_FIRST_CALL: u64 = 32_768;
pub const REPEAT_WINDOW_TOKENS: u64 = 2_048;
pub const REPEAT_MIN_SPAN_TOKENS: u64 = 256;
pub const REPEAT_MIN_OVERLAP_TOKENS: u64 = 128;
pub const REPEAT_RATIO: f64 = 0.90;
pub const REPEAT_CONSECUTIVE: u32 = 3;
pub const REPEAT_CHECK_EVERY_TOKENS: u64 = 64;
pub const SAMPLE_PERCENT_DEFAULT: u8 = 10;
pub const FIRST_CALL_MIN_SAMPLES: usize = 40;
pub const FOLLOW_UP_MIN_SAMPLES: usize = 20;
pub const MIN_CALIBRATION_DAYS: u32 = 7;
pub const SHADOW_MIN_SAMPLES: usize = 30;
pub const SHADOW_MAX_FALSE_POSITIVE_RATE: f64 = 0.05;
pub const IQR_K: f64 = 3.0;
pub const MAX_SAMPLES_PER_BUCKET: usize = 200;
pub const CALIBRATION_META_KEY: &str = "reasoning_calibration_v1";
pub const FOLLOW_UP_TIME_LIMIT: Duration = Duration::from_secs(180);
pub const FIRST_CALL_TIME_LIMIT: Duration = Duration::from_secs(300);

pub const STREAM_CONVERGENCE_SOURCE: &str = "stream-convergence";
pub const MAX_TOKENS_CONTINUATION_SOURCE: &str = "max-tokens-continuation";
pub const EMPTY_RESPONSE_SOURCE: &str = "empty-response";
pub const REASONING_GUARD_SOURCE: &str = "reasoning-guard";

/// Env / runtime switch for one layer of the guard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GuardMode {
    Off,
    Observe,
    #[default]
    On,
}

impl GuardMode {
    fn from_env(name: &str, default: Self) -> Self {
        match std::env::var(name).ok().as_deref().map(str::trim) {
            Some("off") | Some("0") | Some("false") => Self::Off,
            Some("observe") => Self::Observe,
            Some("on") | Some("1") | Some("true") => Self::On,
            _ => default,
        }
    }
}

/// Which physical request this is relative to the latest human prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RequestStage {
    FirstCall,
    FollowUp,
}

/// Sample class used by the calibrator. Only `A` trains the budget line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SampleClass {
    /// Natural stop with visible text or a tool call.
    A,
    /// Empty, truncated, or interrupted without visible output.
    B,
    /// First-call / open-sample outlier versus the follow-up distribution.
    C,
    /// The one no-progress recovery request itself.
    D,
}

/// Why a thinking-only stream was cut locally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterruptKind {
    Budget,
    Repetition,
}

impl InterruptKind {
    pub fn code(self) -> &'static str {
        match self {
            Self::Budget => codes::REASONING_BUDGET,
            Self::Repetition => codes::REASONING_REPETITION,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Budget => "reasoning-budget",
            Self::Repetition => "reasoning-repetition",
        }
    }

    pub fn failure(self) -> LlmFailure {
        let message = match self {
            Self::Budget => "reasoning budget exceeded before producing text or a tool call",
            Self::Repetition => "reasoning started repeating before producing text or a tool call",
        };
        LlmFailure::new(self.code(), message)
    }
}

/// Lifecycle of one stage's calibrator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CalibratorState {
    #[default]
    Collecting,
    Shadow,
    Active,
    RolledBack,
}

/// Env-driven switches plus test overrides.
#[derive(Clone, Debug)]
pub struct GuardSettings {
    pub guard: GuardMode,
    pub repeat: GuardMode,
    pub adaptive: GuardMode,
    pub sample_percent: u8,
}

impl Default for GuardSettings {
    fn default() -> Self {
        Self::from_env()
    }
}

impl GuardSettings {
    pub fn from_env() -> Self {
        let percent = std::env::var("XGRASS_REASONING_SAMPLE_PERCENT")
            .ok()
            .and_then(|value| value.trim().parse::<u8>().ok())
            .unwrap_or(SAMPLE_PERCENT_DEFAULT)
            .min(100);
        Self {
            guard: GuardMode::from_env("XGRASS_REASONING_GUARD", GuardMode::On),
            repeat: GuardMode::from_env("XGRASS_REASONING_REPEAT", GuardMode::On),
            adaptive: GuardMode::from_env("XGRASS_REASONING_ADAPTIVE", GuardMode::On),
            sample_percent: percent,
        }
    }

    /// Lift the local token/time budget so the model can think as long as it
    /// needs. A long thought is not cancelled to start a shorter round.
    /// Repetition detection is left unchanged.
    pub fn apply_unlimited_thinking(&mut self, allow: bool) {
        if allow {
            self.guard = GuardMode::Off;
        }
    }
}

/// Test-only knobs. Production leaves this at default.
#[derive(Clone, Debug, Default)]
pub struct GuardOverrides {
    pub budget: Option<u64>,
    pub time_limit: Option<Duration>,
    pub sample_open: Option<bool>,
    /// Apply the guard even if the env switch is `off` (tests).
    pub force_apply: bool,
}

/// Identity of one calibration bucket. Provider, API, model, effort and role
/// never share samples or limits with another bucket.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalibrationKey {
    pub provider: String,
    #[serde(default)]
    pub api: String,
    pub model: String,
    pub effort: String,
    pub role: String,
}

impl CalibrationKey {
    pub fn as_str(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}",
            self.provider, self.api, self.model, self.effort, self.role
        )
    }
}

/// One finished physical request used for calibration.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReasoningSample {
    pub at_ms: u64,
    pub provider: String,
    #[serde(default)]
    pub api: String,
    pub model: String,
    pub role: String,
    pub effort: String,
    pub stage: RequestStage,
    pub class: SampleClass,
    pub reasoning_tokens: u64,
    pub duration_ms: u64,
    pub truncated: bool,
    pub open_sampled: bool,
    /// True when the request ran with local thinking caps lifted. Stored in
    /// separate buckets so unrestricted lengths do not train the capped line.
    #[serde(default)]
    pub unlimited: bool,
}

impl ReasoningSample {
    pub fn bucket_key(&self) -> String {
        CalibrationKey {
            provider: self.provider.clone(),
            api: self.api.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
            role: self.role.clone(),
        }
        .as_str()
    }
}

/// Snapshot the loop reads before sending a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicySnapshot {
    pub first_call_budget: Option<u64>,
    pub follow_up_budget: Option<u64>,
    pub first_call_state: CalibratorState,
    pub follow_up_state: CalibratorState,
}

impl PolicySnapshot {
    pub fn cold_start() -> Self {
        Self {
            first_call_budget: Some(COLD_START_FIRST_CALL),
            follow_up_budget: Some(COLD_START_FOLLOW_UP),
            first_call_state: CalibratorState::Collecting,
            follow_up_state: CalibratorState::Collecting,
        }
    }

    pub fn budget_for(&self, stage: RequestStage) -> Option<u64> {
        match stage {
            RequestStage::FirstCall => self.first_call_budget,
            RequestStage::FollowUp => self.follow_up_budget,
        }
    }

    pub fn state_for(&self, stage: RequestStage) -> CalibratorState {
        match stage {
            RequestStage::FirstCall => self.first_call_state,
            RequestStage::FollowUp => self.follow_up_state,
        }
    }
}

/// Durable calibration state, stored as one `meta` JSON blob.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalibrationStore {
    #[serde(default)]
    pub first_call: BTreeMap<String, BucketState>,
    #[serde(default)]
    pub follow_up: BTreeMap<String, BucketState>,
    /// Samples collected while `allowUnlimitedThinking` was on. Isolated from
    /// the capped maps so a long unrestricted thought cannot raise the fuse
    /// or evict capped samples.
    #[serde(default)]
    pub unlimited_first_call: BTreeMap<String, BucketState>,
    #[serde(default)]
    pub unlimited_follow_up: BTreeMap<String, BucketState>,
}

/// One (provider, api, model, effort, role, stage) calibrator.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BucketState {
    #[serde(default)]
    pub samples: Vec<ReasoningSample>,
    #[serde(default)]
    pub state: CalibratorState,
    #[serde(default)]
    pub budget: Option<u64>,
    #[serde(default)]
    pub proposed_budget: Option<u64>,
    #[serde(default)]
    pub shadow_class_a: usize,
    #[serde(default)]
    pub shadow_false_positives: usize,
}

impl CalibrationStore {
    pub fn snapshot(&self, key: &CalibrationKey, adaptive: GuardMode) -> PolicySnapshot {
        let first = self.first_call.get(&key.as_str());
        let follow = self.follow_up.get(&key.as_str());
        let first_state = first.map(|bucket| bucket.state).unwrap_or_default();
        let follow_state = follow.map(|bucket| bucket.state).unwrap_or_default();
        let apply = adaptive == GuardMode::On;
        PolicySnapshot {
            first_call_budget: if apply && first_state == CalibratorState::Active {
                first
                    .and_then(|bucket| bucket.budget)
                    .or(Some(COLD_START_FIRST_CALL))
            } else {
                Some(COLD_START_FIRST_CALL)
            },
            follow_up_budget: if apply && follow_state == CalibratorState::Active {
                follow
                    .and_then(|bucket| bucket.budget)
                    .or(Some(COLD_START_FOLLOW_UP))
            } else {
                Some(COLD_START_FOLLOW_UP)
            },
            first_call_state: first_state,
            follow_up_state: follow_state,
        }
    }

    fn bucket_map(
        &mut self,
        unlimited: bool,
        stage: RequestStage,
    ) -> &mut BTreeMap<String, BucketState> {
        match (unlimited, stage) {
            (false, RequestStage::FirstCall) => &mut self.first_call,
            (false, RequestStage::FollowUp) => &mut self.follow_up,
            (true, RequestStage::FirstCall) => &mut self.unlimited_first_call,
            (true, RequestStage::FollowUp) => &mut self.unlimited_follow_up,
        }
    }

    fn follow_up_map(&self, unlimited: bool) -> &BTreeMap<String, BucketState> {
        if unlimited {
            &self.unlimited_follow_up
        } else {
            &self.follow_up
        }
    }

    pub fn record(&mut self, mut sample: ReasoningSample, adaptive: GuardMode) {
        if adaptive == GuardMode::Off {
            return;
        }
        sample.class = classify_sample(&sample, self);
        let key = sample.bucket_key();
        let stage = sample.stage;
        let unlimited = sample.unlimited;
        {
            let map = self.bucket_map(unlimited, stage);
            let bucket = map.entry(key.clone()).or_default();
            if bucket.state == CalibratorState::Shadow && sample.class == SampleClass::A {
                if let Some(proposed) = bucket.proposed_budget {
                    bucket.shadow_class_a += 1;
                    if sample.reasoning_tokens > proposed {
                        bucket.shadow_false_positives += 1;
                    }
                }
            }
            bucket.samples.push(sample);
            if bucket.samples.len() > MAX_SAMPLES_PER_BUCKET {
                let overflow = bucket.samples.len() - MAX_SAMPLES_PER_BUCKET;
                bucket.samples.drain(0..overflow);
            }
        }
        if let Some(bucket) = self.bucket_map(unlimited, stage).get_mut(&key) {
            bucket.recompute(stage);
        }
    }
}

fn classify_sample(sample: &ReasoningSample, store: &CalibrationStore) -> SampleClass {
    if sample.class == SampleClass::D {
        return SampleClass::D;
    }
    if sample.truncated {
        return SampleClass::B;
    }
    if sample.stage == RequestStage::FirstCall || sample.open_sampled {
        if let Some(follow) = store
            .follow_up_map(sample.unlimited)
            .get(&sample.bucket_key())
        {
            let mut tokens: Vec<u64> = follow
                .samples
                .iter()
                .filter(|entry| entry.class == SampleClass::A)
                .map(|entry| entry.reasoning_tokens)
                .collect();
            if tokens.len() >= FOLLOW_UP_MIN_SAMPLES {
                tokens.sort_unstable();
                let line = tail_line(&tokens);
                if (sample.reasoning_tokens as f64) > line {
                    return SampleClass::C;
                }
            }
        }
    }
    SampleClass::A
}

impl BucketState {
    fn recompute(&mut self, stage: RequestStage) {
        if self.state == CalibratorState::RolledBack {
            return;
        }
        let mut tokens: Vec<u64> = self
            .samples
            .iter()
            .filter(|sample| sample.class == SampleClass::A)
            .map(|sample| sample.reasoning_tokens)
            .collect();
        let min_samples = match stage {
            RequestStage::FirstCall => FIRST_CALL_MIN_SAMPLES,
            RequestStage::FollowUp => FOLLOW_UP_MIN_SAMPLES,
        };
        if tokens.len() < min_samples {
            return;
        }
        let span_ms = self
            .samples
            .iter()
            .filter(|sample| sample.class == SampleClass::A)
            .map(|sample| sample.at_ms)
            .max()
            .unwrap_or(0)
            .saturating_sub(
                self.samples
                    .iter()
                    .filter(|sample| sample.class == SampleClass::A)
                    .map(|sample| sample.at_ms)
                    .min()
                    .unwrap_or(0),
            );
        if span_ms < u64::from(MIN_CALIBRATION_DAYS) * 24 * 60 * 60 * 1000 {
            return;
        }
        tokens.sort_unstable();
        let p50 = percentile(&tokens, 50.0);
        let line = tail_line(&tokens).max(p50) as u64;
        match self.state {
            CalibratorState::Collecting => {
                self.proposed_budget = Some(line);
                self.shadow_class_a = 0;
                self.shadow_false_positives = 0;
                self.state = CalibratorState::Shadow;
            }
            CalibratorState::Shadow => {
                self.proposed_budget = Some(line);
                if self.shadow_class_a >= SHADOW_MIN_SAMPLES {
                    let rate = self.shadow_false_positives as f64 / self.shadow_class_a as f64;
                    if rate <= SHADOW_MAX_FALSE_POSITIVE_RATE {
                        self.budget = Some(line);
                        self.state = CalibratorState::Active;
                    } else {
                        self.budget = None;
                        self.proposed_budget = None;
                        self.state = CalibratorState::RolledBack;
                    }
                }
            }
            CalibratorState::Active => {
                let current = self.budget.unwrap_or(line);
                let recent: Vec<&ReasoningSample> = self
                    .samples
                    .iter()
                    .rev()
                    .filter(|sample| sample.class == SampleClass::A)
                    .take(SHADOW_MIN_SAMPLES.max(min_samples))
                    .collect();
                if recent.len() >= SHADOW_MIN_SAMPLES {
                    let cuts = recent
                        .iter()
                        .filter(|sample| sample.reasoning_tokens > current)
                        .count();
                    let rate = cuts as f64 / recent.len() as f64;
                    if rate > SHADOW_MAX_FALSE_POSITIVE_RATE {
                        self.budget = None;
                        self.proposed_budget = None;
                        self.state = CalibratorState::RolledBack;
                        return;
                    }
                }
                self.budget = Some(line);
            }
            CalibratorState::RolledBack => {}
        }
    }
}

fn tail_line(sorted: &[u64]) -> f64 {
    let p75 = percentile(sorted, 75.0);
    let p25 = percentile(sorted, 25.0);
    p75 + IQR_K * (p75 - p25)
}

fn percentile(sorted: &[u64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0] as f64;
    }
    let idx = (p / 100.0) * (sorted.len() - 1) as f64;
    let lo = idx.floor() as usize;
    let hi = idx.ceil() as usize;
    if lo == hi {
        sorted[lo] as f64
    } else {
        let weight = idx - lo as f64;
        sorted[lo] as f64 * (1.0 - weight) + sorted[hi] as f64 * weight
    }
}

/// Persistence backend for [`CalibrationStore`].
pub trait ReasoningCalibrator: Send + Sync {
    fn snapshot(&self, key: &CalibrationKey) -> PolicySnapshot;
    fn record(&self, sample: ReasoningSample);
}

/// In-memory calibrator used by tests and as a fallback.
#[derive(Default)]
pub struct MemoryCalibrator {
    inner: Mutex<CalibrationStore>,
    adaptive: GuardMode,
}

impl MemoryCalibrator {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(CalibrationStore::default()),
            adaptive: GuardMode::On,
        }
    }

    pub fn with_store(store: CalibrationStore, adaptive: GuardMode) -> Self {
        Self {
            inner: Mutex::new(store),
            adaptive,
        }
    }

    pub fn store(&self) -> CalibrationStore {
        self.inner.lock().expect("calibrator lock").clone()
    }
}

impl ReasoningCalibrator for MemoryCalibrator {
    fn snapshot(&self, key: &CalibrationKey) -> PolicySnapshot {
        self.inner
            .lock()
            .expect("calibrator lock")
            .snapshot(key, self.adaptive)
    }

    fn record(&self, sample: ReasoningSample) {
        self.inner
            .lock()
            .expect("calibrator lock")
            .record(sample, self.adaptive);
    }
}

/// Whether the thinking-only fuse runs for this chat route.
pub fn guard_applies(_route: &ProviderRoute, _profile: &ModelProfile) -> bool {
    true
}

/// Official DeepSeek Chat Completions host (not a gateway URL substring).
pub fn is_official_deepseek_completions(route: &ProviderRoute) -> bool {
    if route.id != "deepseek" || route.api != "openai-completions" {
        return false;
    }
    let Ok(url) = reqwest::Url::parse(&route.base_url) else {
        return false;
    };
    url.host_str() == Some("api.deepseek.com")
}

pub fn is_request_only_developer(message: &Message) -> bool {
    matches!(
        message.source().kind.as_str(),
        STREAM_CONVERGENCE_SOURCE
            | MAX_TOKENS_CONTINUATION_SOURCE
            | EMPTY_RESPONSE_SOURCE
            | REASONING_GUARD_SOURCE
    )
}

pub fn is_human_input(message: &Message) -> bool {
    matches!(message, Message::User { source, .. } if source.is_human_input())
}

/// Classify one outgoing request. Recovery is never a first-call.
pub fn classify_stage(messages: &[Message], recovery: bool) -> RequestStage {
    if recovery {
        return RequestStage::FollowUp;
    }
    let Some(idx) = messages.iter().rposition(is_human_input) else {
        return RequestStage::FollowUp;
    };
    for message in &messages[idx + 1..] {
        if is_request_only_developer(message) {
            continue;
        }
        return RequestStage::FollowUp;
    }
    RequestStage::FirstCall
}

pub fn has_visible_output(content: &[ContentBlock]) -> bool {
    content.iter().any(|block| match block {
        ContentBlock::Text { text } => !text.trim().is_empty(),
        ContentBlock::ToolCall { .. } => true,
        _ => false,
    })
}

/// Sliding-window consecutive-repeat detector over estimated thinking tokens.
#[derive(Clone, Debug, Default)]
pub struct RepeatDetector {
    window: VecDeque<String>,
    window_tokens: u64,
    since_check: u64,
    consecutive: u32,
}

impl RepeatDetector {
    pub fn push(&mut self, text: &str) -> bool {
        let mut hit = false;
        for unit in tokenize(text) {
            self.window.push_back(unit);
            self.window_tokens += 1;
            while self.window_tokens > REPEAT_WINDOW_TOKENS {
                self.window.pop_front();
                self.window_tokens -= 1;
            }
            self.since_check += 1;
            if self.since_check >= REPEAT_CHECK_EVERY_TOKENS {
                self.since_check = 0;
                if self.find_repeat() {
                    self.consecutive += 1;
                } else {
                    self.consecutive = 0;
                }
            }
            if self.consecutive >= REPEAT_CONSECUTIVE {
                hit = true;
            }
        }
        hit
    }

    fn find_repeat(&self) -> bool {
        let window: Vec<&String> = self.window.iter().collect();
        let n = window.len();
        if n < (REPEAT_MIN_SPAN_TOKENS * 2) as usize {
            return false;
        }
        let max_l = n / 2;
        let min_l = REPEAT_MIN_SPAN_TOKENS.max(REPEAT_MIN_OVERLAP_TOKENS) as usize;
        if max_l < min_l {
            return false;
        }
        for len in (min_l..=max_l).rev() {
            let suffix = &window[n - len..];
            let prev = &window[n - 2 * len..n - len];
            if overlap_ratio(suffix, prev) >= REPEAT_RATIO {
                return true;
            }
        }
        false
    }
}

fn overlap_ratio(left: &[&String], right: &[&String]) -> f64 {
    let n = left.len().min(right.len());
    if n == 0 {
        return 0.0;
    }
    let matches = left.iter().zip(right).filter(|(a, b)| a == b).count();
    matches as f64 / n as f64
}

fn tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut cjk = 0u32;
    let mut other = 0u32;
    for ch in text.chars() {
        if ch.is_whitespace() {
            continue;
        }
        buf.push(ch);
        if is_cjk(ch) {
            cjk += 1;
        } else {
            other += 1;
        }
        if cjk * 2 + other >= 4 {
            out.push(std::mem::take(&mut buf));
            cjk = 0;
            other = 0;
        }
    }
    if !buf.is_empty() {
        out.push(buf);
    }
    out
}

/// Live per-request thinking-only fuse.
pub struct LiveGuard {
    pub settings: GuardSettings,
    pub stage: RequestStage,
    pub budget: Option<u64>,
    pub time_limit: Option<Duration>,
    pub open_sampled: bool,
    pub thinking_only: bool,
    pub tokens: CompletionTokenCounter,
    pub repeat: RepeatDetector,
    pub started: Instant,
}

impl LiveGuard {
    pub fn deadline(&self) -> Option<Instant> {
        if !self.thinking_only {
            return None;
        }
        self.time_limit.map(|limit| self.started + limit)
    }

    pub fn on_visible_output(&mut self) {
        self.thinking_only = false;
    }

    pub fn on_reasoning_delta(&mut self, text: &str) -> Option<InterruptKind> {
        if !self.thinking_only {
            return None;
        }
        if self.settings.repeat != GuardMode::Off && self.repeat.push(text) {
            if self.settings.repeat == GuardMode::On {
                return Some(InterruptKind::Repetition);
            }
        }
        self.tokens.push(text);
        self.check_budget()
    }

    pub fn check_budget(&self) -> Option<InterruptKind> {
        if !self.thinking_only || self.settings.guard != GuardMode::On {
            return None;
        }
        let over_tokens = self
            .budget
            .is_some_and(|budget| self.tokens.tokens() >= budget);
        let over_time = self
            .time_limit
            .is_some_and(|limit| self.started.elapsed() >= limit);
        if over_tokens || over_time {
            Some(InterruptKind::Budget)
        } else {
            None
        }
    }

    pub fn reasoning_tokens(&self) -> u64 {
        self.tokens.tokens()
    }
}

/// Decision for one outgoing model call.
pub struct RequestDecision {
    pub live: Option<LiveGuard>,
    pub stage: RequestStage,
    pub open_sampled: bool,
    pub key: CalibrationKey,
}

pub fn decide_request(
    route: &ProviderRoute,
    profile: &ModelProfile,
    messages: &[Message],
    recovery: bool,
    effort: Option<&str>,
    role: &str,
    calibrator: Option<&dyn ReasoningCalibrator>,
    settings: &GuardSettings,
    overrides: &GuardOverrides,
) -> RequestDecision {
    let key = CalibrationKey {
        provider: route.id.clone(),
        api: route.api.clone(),
        model: profile.id.clone(),
        effort: effort.unwrap_or("default").to_string(),
        role: role.to_string(),
    };
    let stage = classify_stage(messages, recovery);
    let applies = overrides.force_apply || guard_applies(route, profile);
    if !applies || settings.guard == GuardMode::Off && settings.repeat == GuardMode::Off {
        return RequestDecision {
            live: None,
            stage,
            open_sampled: false,
            key,
        };
    }
    let snapshot = calibrator
        .map(|calibrator| calibrator.snapshot(&key))
        .unwrap_or_else(PolicySnapshot::cold_start);
    let open_sampled = decide_open(
        stage,
        snapshot.state_for(stage),
        recovery,
        settings,
        overrides,
    );
    // Unlimited thinking turns the fuse off (`guard = Off`). Do not still
    // arm a token/time deadline that would cancel a long thought.
    let cap_budget = settings.guard == GuardMode::On && !open_sampled;
    let budget = if cap_budget {
        overrides.budget.or_else(|| snapshot.budget_for(stage))
    } else {
        None
    };
    let time_limit = if cap_budget {
        overrides.time_limit.or(match stage {
            RequestStage::FirstCall => Some(FIRST_CALL_TIME_LIMIT),
            RequestStage::FollowUp => Some(FOLLOW_UP_TIME_LIMIT),
        })
    } else {
        None
    };
    RequestDecision {
        live: Some(LiveGuard {
            settings: settings.clone(),
            stage,
            budget,
            time_limit,
            open_sampled,
            thinking_only: true,
            tokens: CompletionTokenCounter::default(),
            repeat: RepeatDetector::default(),
            started: Instant::now(),
        }),
        stage,
        open_sampled,
        key,
    }
}

fn decide_open(
    _stage: RequestStage,
    _state: CalibratorState,
    recovery: bool,
    settings: &GuardSettings,
    overrides: &GuardOverrides,
) -> bool {
    if recovery {
        return false;
    }
    if let Some(forced) = overrides.sample_open {
        return forced;
    }
    if settings.adaptive == GuardMode::Off {
        return false;
    }
    sample_roll(settings.sample_percent)
}

fn sample_roll(percent: u8) -> bool {
    if percent == 0 {
        return false;
    }
    if percent >= 100 {
        return true;
    }
    thread_local! {
        static SEQ: Cell<u64> = const { Cell::new(0) };
    }
    let seq = SEQ.with(|cell| {
        let next = cell.get().wrapping_add(1);
        cell.set(next);
        next
    });
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    (nanos.wrapping_mul(0x9E3779B97F4A7C15) ^ seq) % 100 < u64::from(percent)
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub fn progress_reminder(kind: InterruptKind) -> Message {
    let text = match kind {
        InterruptKind::Budget => {
            "The previous attempt was interrupted after exceeding the reasoning budget without producing any text or tool call. Keep reasoning brief, call tools directly or give the conclusion, and do not re-derive facts already confirmed in this task."
        }
        InterruptKind::Repetition => {
            "The previous attempt was interrupted because reasoning started repeating without producing any text or tool call. Keep reasoning brief, call tools directly or give the conclusion, and do not re-derive facts already confirmed in this task."
        }
    };
    Message::developer(vec![ContentBlock::text(text)], REASONING_GUARD_SOURCE)
}

pub fn empty_response_reminder() -> Message {
    Message::developer(
        vec![ContentBlock::text(
            "The previous attempt finished reasoning without producing any text or tool call. Continue more briefly: give a concise conclusion or make the planned tool call without re-deriving facts already confirmed.",
        )],
        EMPTY_RESPONSE_SOURCE,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::MessageSource;

    fn human(text: &str) -> Message {
        Message::User {
            id: "h".into(),
            content: vec![ContentBlock::text(text)],
            source: MessageSource::human_input(),
        }
    }

    fn repeating_span() -> String {
        "the same private reasoning paragraph repeats here. ".repeat(80)
    }

    #[test]
    fn message_user_is_not_a_first_call() {
        let messages = vec![Message::user("hi")];
        assert_eq!(classify_stage(&messages, false), RequestStage::FollowUp);
        assert_eq!(
            classify_stage(&[human("hi")], false),
            RequestStage::FirstCall
        );
        assert_eq!(classify_stage(&[human("hi")], true), RequestStage::FollowUp);
    }

    #[test]
    fn assistant_after_human_is_follow_up() {
        let messages = vec![
            human("hi"),
            Message::assistant(vec![ContentBlock::text("ok")], "deepseek", "m"),
        ];
        assert_eq!(classify_stage(&messages, false), RequestStage::FollowUp);
    }

    #[test]
    fn request_only_developer_does_not_break_first_call() {
        let messages = vec![human("hi"), empty_response_reminder()];
        assert_eq!(classify_stage(&messages, false), RequestStage::FirstCall);
    }

    #[test]
    fn official_deepseek_is_exact_host() {
        let route = ProviderRoute {
            id: "deepseek".into(),
            api: "openai-completions".into(),
            base_url: "https://api.deepseek.com/v1".into(),
            ..Default::default()
        };
        assert!(is_official_deepseek_completions(&route));
        let route = ProviderRoute {
            base_url: "https://gateway.example.com/api.deepseek.com".into(),
            ..route.clone()
        };
        assert!(!is_official_deepseek_completions(&route));
        let route = ProviderRoute {
            id: "opencode-go".into(),
            api: "openai-completions".into(),
            base_url: "https://opencode.ai/v1".into(),
            ..Default::default()
        };
        assert!(!is_official_deepseek_completions(&route));
    }

    #[test]
    fn guard_applies_to_every_chat_model() {
        let route = ProviderRoute {
            id: "opencode-go".into(),
            ..Default::default()
        };
        let profile = ModelProfile {
            id: "glm-4.7".into(),
            ..Default::default()
        };
        assert!(guard_applies(&route, &profile));
        let route = ProviderRoute {
            id: "openai".into(),
            ..Default::default()
        };
        assert!(guard_applies(&route, &profile));
        let route = ProviderRoute {
            id: "deepseek".into(),
            ..Default::default()
        };
        let profile = ModelProfile {
            id: "deepseek-v4.1-flash".into(),
            ..profile
        };
        assert!(guard_applies(&route, &profile));
    }

    #[test]
    fn repeat_detector_needs_consecutive_long_spans() {
        let mut detector = RepeatDetector::default();
        let span = repeating_span();
        assert!(!detector.push("short unique notes about the task"));
        let mut hit = false;
        for _ in 0..8 {
            if detector.push(&span) {
                hit = true;
                break;
            }
        }
        assert!(hit, "repeating a long span should trip the detector");
    }

    #[test]
    fn similar_phrases_are_not_enough() {
        let mut detector = RepeatDetector::default();
        detector.push("I should inspect the file and then run the tests. ");
        detector.push("Maybe I should inspect another file after that. ");
        detector.push("The tests will tell me whether the change worked. ");
        assert!(!detector.push("I should inspect the file and then run the tests. "));
    }

    #[test]
    fn live_guard_budget_fires_before_visible_output() {
        let mut guard = LiveGuard {
            settings: GuardSettings {
                guard: GuardMode::On,
                repeat: GuardMode::Off,
                adaptive: GuardMode::Off,
                sample_percent: 0,
            },
            stage: RequestStage::FollowUp,
            budget: Some(8),
            time_limit: None,
            open_sampled: false,
            thinking_only: true,
            tokens: CompletionTokenCounter::default(),
            repeat: RepeatDetector::default(),
            started: Instant::now(),
        };
        let kind = guard.on_reasoning_delta(&"abcd".repeat(20));
        assert_eq!(kind, Some(InterruptKind::Budget));
        guard.on_visible_output();
        assert_eq!(guard.on_reasoning_delta(&"abcd".repeat(20)), None);
    }

    #[test]
    fn unlimited_thinking_skips_budget_but_keeps_repetition() {
        let mut settings = GuardSettings {
            guard: GuardMode::On,
            repeat: GuardMode::On,
            adaptive: GuardMode::Off,
            sample_percent: 0,
        };
        settings.apply_unlimited_thinking(true);
        assert_eq!(settings.guard, GuardMode::Off);
        assert_eq!(settings.repeat, GuardMode::On);

        let mut guard = LiveGuard {
            settings: settings.clone(),
            stage: RequestStage::FollowUp,
            budget: Some(8),
            time_limit: None,
            open_sampled: false,
            thinking_only: true,
            tokens: CompletionTokenCounter::default(),
            repeat: RepeatDetector::default(),
            started: Instant::now(),
        };
        assert_eq!(guard.on_reasoning_delta(&"abcd".repeat(20)), None);

        let span = repeating_span();
        let mut hit = None;
        for _ in 0..8 {
            if let Some(kind) = guard.on_reasoning_delta(&span) {
                hit = Some(kind);
                break;
            }
        }
        assert_eq!(hit, Some(InterruptKind::Repetition));
    }

    #[test]
    fn unlimited_thinking_does_not_arm_a_deadline() {
        let route = ProviderRoute {
            id: "deepseek".into(),
            ..Default::default()
        };
        let profile = ModelProfile {
            id: "deepseek-v4-flash".into(),
            ..Default::default()
        };
        let mut settings = GuardSettings {
            guard: GuardMode::On,
            repeat: GuardMode::On,
            adaptive: GuardMode::Off,
            sample_percent: 0,
        };
        settings.apply_unlimited_thinking(true);
        let decision = decide_request(
            &route,
            &profile,
            &[human("hi")],
            false,
            Some("high"),
            "lead",
            None,
            &settings,
            &GuardOverrides {
                budget: Some(8),
                time_limit: Some(Duration::from_secs(1)),
                sample_open: Some(false),
                force_apply: true,
            },
        );
        let live = decision.live.expect("repeat detector still lives");
        assert_eq!(live.budget, None);
        assert_eq!(live.time_limit, None);
        assert_eq!(live.deadline(), None);
        assert_eq!(live.settings.repeat, GuardMode::On);
    }

    #[test]
    fn open_sample_has_no_budget() {
        let route = ProviderRoute {
            id: "deepseek".into(),
            ..Default::default()
        };
        let profile = ModelProfile {
            id: "deepseek-v4-flash".into(),
            ..Default::default()
        };
        let decision = decide_request(
            &route,
            &profile,
            &[human("hi")],
            false,
            Some("high"),
            "lead",
            None,
            &GuardSettings {
                guard: GuardMode::On,
                repeat: GuardMode::On,
                adaptive: GuardMode::On,
                sample_percent: 0,
            },
            &GuardOverrides {
                sample_open: Some(true),
                ..Default::default()
            },
        );
        assert!(decision.open_sampled);
        assert_eq!(decision.live.unwrap().budget, None);
    }

    #[test]
    fn first_call_uses_cold_start_budget_while_collecting() {
        let route = ProviderRoute {
            id: "openai".into(),
            api: "openai-completions".into(),
            ..Default::default()
        };
        let profile = ModelProfile {
            id: "gpt-5.2".into(),
            ..Default::default()
        };
        let decision = decide_request(
            &route,
            &profile,
            &[human("hi")],
            false,
            Some("high"),
            "lead",
            None,
            &GuardSettings {
                guard: GuardMode::On,
                repeat: GuardMode::On,
                adaptive: GuardMode::On,
                sample_percent: 0,
            },
            &GuardOverrides::default(),
        );
        assert_eq!(decision.stage, RequestStage::FirstCall);
        assert!(!decision.open_sampled);
        let live = decision.live.unwrap();
        assert_eq!(live.budget, Some(COLD_START_FIRST_CALL));
        assert_eq!(live.time_limit, Some(FIRST_CALL_TIME_LIMIT));
        assert_eq!(decision.key.api, "openai-completions");
        assert_eq!(decision.key.model, "gpt-5.2");
    }

    #[test]
    fn follow_up_uses_cold_start_budget() {
        let route = ProviderRoute {
            id: "anthropic".into(),
            api: "anthropic-messages".into(),
            ..Default::default()
        };
        let profile = ModelProfile {
            id: "claude-opus-4-6".into(),
            ..Default::default()
        };
        let messages = vec![
            human("hi"),
            Message::assistant(
                vec![ContentBlock::text("ok")],
                "anthropic",
                "claude-opus-4-6",
            ),
        ];
        let decision = decide_request(
            &route,
            &profile,
            &messages,
            false,
            Some("high"),
            "lead",
            None,
            &GuardSettings {
                guard: GuardMode::On,
                repeat: GuardMode::On,
                adaptive: GuardMode::On,
                sample_percent: 0,
            },
            &GuardOverrides::default(),
        );
        assert_eq!(decision.stage, RequestStage::FollowUp);
        assert!(!decision.open_sampled);
        let live = decision.live.unwrap();
        assert_eq!(live.budget, Some(COLD_START_FOLLOW_UP));
        assert_eq!(live.time_limit, Some(FOLLOW_UP_TIME_LIMIT));
    }

    #[test]
    fn recovery_is_never_open_sampled() {
        let route = ProviderRoute {
            id: "deepseek".into(),
            ..Default::default()
        };
        let profile = ModelProfile {
            id: "deepseek-v4-flash".into(),
            ..Default::default()
        };
        let decision = decide_request(
            &route,
            &profile,
            &[human("hi")],
            true,
            Some("high"),
            "lead",
            None,
            &GuardSettings {
                guard: GuardMode::On,
                repeat: GuardMode::On,
                adaptive: GuardMode::On,
                sample_percent: 100,
            },
            &GuardOverrides {
                sample_open: Some(true),
                ..Default::default()
            },
        );
        assert_eq!(decision.stage, RequestStage::FollowUp);
        assert!(!decision.open_sampled);
    }

    fn class_a_sample(stage: RequestStage, tokens: u64, at_ms: u64) -> ReasoningSample {
        ReasoningSample {
            at_ms,
            provider: "deepseek".into(),
            api: "openai-completions".into(),
            model: "flash".into(),
            role: "lead".into(),
            effort: "high".into(),
            stage,
            class: SampleClass::A,
            reasoning_tokens: tokens,
            duration_ms: 100,
            truncated: false,
            open_sampled: false,
            unlimited: false,
        }
    }

    #[test]
    fn first_call_and_follow_up_calibrate_independently() {
        let mut store = CalibrationStore::default();
        let day = 24 * 60 * 60 * 1000;
        for i in 0..40u64 {
            let mut sample = class_a_sample(RequestStage::FirstCall, 20_000 + i, i * day / 4);
            sample.class = SampleClass::A;
            store.record(sample, GuardMode::On);
        }
        for i in 0..30u64 {
            store.record(
                class_a_sample(RequestStage::FollowUp, 2_000 + i, i * day / 3),
                GuardMode::On,
            );
        }
        let key = CalibrationKey {
            provider: "deepseek".into(),
            api: "openai-completions".into(),
            model: "flash".into(),
            effort: "high".into(),
            role: "lead".into(),
        };
        let first = store.first_call.get(&key.as_str()).unwrap();
        let follow = store.follow_up.get(&key.as_str()).unwrap();
        assert_ne!(first.state, CalibratorState::Collecting);
        assert_ne!(follow.state, CalibratorState::Collecting);
        if let (Some(first_budget), Some(follow_budget)) = (
            first.proposed_budget.or(first.budget),
            follow.proposed_budget.or(follow.budget),
        ) {
            assert!(first_budget > follow_budget);
        }
    }

    fn bucket_key(
        provider: &str,
        api: &str,
        model: &str,
        effort: &str,
        role: &str,
    ) -> CalibrationKey {
        CalibrationKey {
            provider: provider.into(),
            api: api.into(),
            model: model.into(),
            effort: effort.into(),
            role: role.into(),
        }
    }

    #[test]
    fn models_do_not_share_calibration() {
        let mut store = CalibrationStore::default();
        let day = 24 * 60 * 60 * 1000;
        for i in 0..30u64 {
            store.record(
                class_a_sample(RequestStage::FollowUp, 2_000 + i, i * day / 3),
                GuardMode::On,
            );
        }
        for i in 0..30u64 {
            let mut sample = class_a_sample(RequestStage::FollowUp, 50_000 + i, i * day / 3);
            sample.model = "other".into();
            store.record(sample, GuardMode::On);
        }
        for i in 0..10u64 {
            let mut sample = class_a_sample(RequestStage::FollowUp, 8_000 + i, i * day / 3);
            sample.api = "openai-responses".into();
            store.record(sample, GuardMode::On);
        }
        let flash = bucket_key("deepseek", "openai-completions", "flash", "high", "lead");
        let other = bucket_key("deepseek", "openai-completions", "other", "high", "lead");
        let other_api = bucket_key("deepseek", "openai-responses", "flash", "high", "lead");
        let flash_bucket = store.follow_up.get(&flash.as_str()).unwrap();
        let other_bucket = store.follow_up.get(&other.as_str()).unwrap();
        let api_bucket = store.follow_up.get(&other_api.as_str()).unwrap();
        assert_eq!(flash_bucket.samples.len(), 30);
        assert_eq!(other_bucket.samples.len(), 30);
        assert_eq!(api_bucket.samples.len(), 10);
        let flash_line = flash_bucket
            .proposed_budget
            .or(flash_bucket.budget)
            .unwrap();
        let other_line = other_bucket
            .proposed_budget
            .or(other_bucket.budget)
            .unwrap();
        assert!(flash_line < other_line);
        assert_eq!(
            store.snapshot(&flash, GuardMode::On).follow_up_state,
            CalibratorState::Shadow
        );
        assert_eq!(
            store.snapshot(&other_api, GuardMode::On).follow_up_state,
            CalibratorState::Collecting
        );
        for i in 0..250u64 {
            let mut sample = class_a_sample(RequestStage::FollowUp, 1_000, i);
            sample.model = "flood".into();
            store.record(sample, GuardMode::On);
        }
        assert_eq!(
            store.follow_up.get(&flash.as_str()).unwrap().samples.len(),
            30
        );
        let flood = bucket_key("deepseek", "openai-completions", "flood", "high", "lead");
        assert_eq!(
            store.follow_up.get(&flood.as_str()).unwrap().samples.len(),
            MAX_SAMPLES_PER_BUCKET
        );
    }

    #[test]
    fn unlimited_thinking_samples_are_stored_separately_and_do_not_train_capped_budget() {
        let mut store = CalibrationStore::default();
        let day = 24 * 60 * 60 * 1000;
        let key = bucket_key("deepseek", "openai-completions", "flash", "high", "lead");
        for i in 0..30u64 {
            store.record(
                class_a_sample(RequestStage::FollowUp, 2_000 + i, i * day / 3),
                GuardMode::On,
            );
        }
        for i in 0..30u64 {
            let mut sample = class_a_sample(RequestStage::FollowUp, 80_000 + i, i * day / 3);
            sample.unlimited = true;
            store.record(sample, GuardMode::On);
        }
        for i in 0..10u64 {
            let mut sample = class_a_sample(RequestStage::FirstCall, 90_000 + i, i * day / 3);
            sample.unlimited = true;
            store.record(sample, GuardMode::On);
        }
        assert_eq!(
            store.follow_up.get(&key.as_str()).unwrap().samples.len(),
            30
        );
        assert_eq!(
            store
                .unlimited_follow_up
                .get(&key.as_str())
                .unwrap()
                .samples
                .len(),
            30
        );
        assert_eq!(
            store
                .unlimited_first_call
                .get(&key.as_str())
                .unwrap()
                .samples
                .len(),
            10
        );
        assert!(store
            .follow_up
            .get(&key.as_str())
            .unwrap()
            .samples
            .iter()
            .all(|sample| !sample.unlimited && sample.reasoning_tokens < 3_000));
        let capped_line = store
            .follow_up
            .get(&key.as_str())
            .unwrap()
            .proposed_budget
            .or(store.follow_up.get(&key.as_str()).unwrap().budget)
            .unwrap();
        let unlimited_line = store
            .unlimited_follow_up
            .get(&key.as_str())
            .unwrap()
            .proposed_budget
            .or(store.unlimited_follow_up.get(&key.as_str()).unwrap().budget)
            .unwrap();
        assert!(capped_line < unlimited_line);
        let snap = store.snapshot(&key, GuardMode::On);
        assert_eq!(snap.follow_up_budget, Some(COLD_START_FOLLOW_UP));
        assert_eq!(snap.follow_up_state, CalibratorState::Shadow);
    }

    #[test]
    fn class_b_and_c_do_not_train_the_line() {
        let mut store = CalibrationStore::default();
        let day = 24 * 60 * 60 * 1000;
        for i in 0..25u64 {
            store.record(
                class_a_sample(RequestStage::FollowUp, 1_000, i * day / 2),
                GuardMode::On,
            );
        }
        let mut truncated = class_a_sample(RequestStage::FollowUp, 80_000, 20 * day);
        truncated.truncated = true;
        truncated.class = SampleClass::B;
        store.record(truncated, GuardMode::On);
        let key = CalibrationKey {
            provider: "deepseek".into(),
            api: "openai-completions".into(),
            model: "flash".into(),
            effort: "high".into(),
            role: "lead".into(),
        };
        let follow = store.follow_up.get(&key.as_str()).unwrap();
        let trained: Vec<u64> = follow
            .samples
            .iter()
            .filter(|sample| sample.class == SampleClass::A)
            .map(|sample| sample.reasoning_tokens)
            .collect();
        assert!(trained.iter().all(|tokens| *tokens == 1_000));
        assert!(follow
            .samples
            .iter()
            .any(|sample| sample.class == SampleClass::B));
    }

    #[test]
    fn shadow_then_active_then_rollback() {
        let mut bucket = BucketState::default();
        let day = 24 * 60 * 60 * 1000;
        for i in 0..25u64 {
            bucket
                .samples
                .push(class_a_sample(RequestStage::FollowUp, 1_000, i * day / 2));
        }
        bucket.recompute(RequestStage::FollowUp);
        assert_eq!(bucket.state, CalibratorState::Shadow);
        assert!(bucket.proposed_budget.is_some());
        bucket.shadow_class_a = 30;
        bucket.shadow_false_positives = 0;
        bucket.recompute(RequestStage::FollowUp);
        assert_eq!(bucket.state, CalibratorState::Active);
        for i in 0..30u64 {
            bucket
                .samples
                .push(class_a_sample(RequestStage::FollowUp, 80_000, 20 * day + i));
        }
        bucket.recompute(RequestStage::FollowUp);
        assert_eq!(bucket.state, CalibratorState::RolledBack);
        assert!(bucket.budget.is_none());
    }

    #[test]
    fn lower_effort_only_drops_one_step() {
        let mut policy = crate::llm::ReasoningRequestPolicy {
            explicit: true,
            selected_id: Some("max".into()),
            wire: Some("max".into()),
            lower_id: Some("high".into()),
            lower_wire: Some("high".into()),
            supports_explicit_toggle: true,
        };
        assert!(policy.apply_downgrade());
        assert_eq!(policy.selected_id.as_deref(), Some("high"));
        assert_eq!(policy.wire.as_deref(), Some("high"));
        assert!(!policy.apply_downgrade());
    }
}
