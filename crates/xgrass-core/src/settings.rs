//! User-editable settings persisted in `xgrass.db`.
//!
//! Stored values override the process environment on the next start. The API
//! key is kept in the database but never returned by the read endpoint:
//! callers only learn whether one is present.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::{normalize_or_create_dir, parse_thinking, Config};
use crate::db::Db;
use xgrass_harness::llm::{ModelProfile, ProviderRoute};
use xgrass_sandbox::SandboxMode;

/// The id older builds used for the built-in DeepSeek row. New databases start
/// with no providers; existing rows are demoted to a plain catalog entry.
pub const BUILTIN_PROVIDER_ID: &str = "deepseek";

/// The desktop screenshot hotkey used when none has been recorded yet.
pub const DEFAULT_SCREENSHOT_SHORTCUT: &str = "Control+Alt+Shift+A";

/// Local Models catalog ids offered for auto-speak.
pub const AUTO_TTS_MODELS: &[&str] = &["mili-tts", "zhima-tts", "lvdou-tts"];
/// Local Models catalog ids offered for voice input.
pub const AUTO_ASR_MODELS: &[&str] = &["sensevoice-small"];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderModel {
    pub id: String,
    pub name: String,
    /// Per-model reasoning levels. Absent inherits the catalog (a hand-declared
    /// model then does not reason); `false` disables reasoning; a dict lists
    /// the picker levels and the wire spelling each sends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_efforts: Option<crate::reasoning::ModelReasoningEfforts>,
    /// The user's declared context window in tokens. Takes priority over a
    /// detected or catalog window; empty means fall through.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// The last window a model-list probe (or the catalog) reported. Shown in
    /// the editor and used only until the user declares their own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detected_context_window: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Provider {
    pub id: String,
    pub display_name: String,
    pub base_url: String,
    /// Stored in SQLite only. Views reduce this to `hasApiKey`.
    pub api_key: Option<String>,
    pub models: Vec<ProviderModel>,
    /// Legacy marker from builds that shipped a built-in row. Migration clears
    /// it; new rows are always `false` and nothing is protected from deletion.
    pub builtin: bool,
    /// `catalog` or `custom` (`builtin` only survives in unmigrated rows).
    pub source: String,
    /// Environment variables that can supply the API key, in lookup order.
    pub env: Vec<String>,
    /// Environment variables the provider uses to build its endpoint.
    pub base_url_env: Vec<String>,
    /// `normal` / `always`; absent keeps the default (transient errors only).
    pub retry_mode: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderInput {
    pub id: String,
    pub display_name: String,
    pub base_url: String,
    /// Absent or blank keeps the stored key.
    pub api_key: Option<String>,
    pub models: Vec<ProviderModel>,
    pub source: Option<String>,
    #[serde(default)]
    pub env: Vec<String>,
    #[serde(default)]
    pub base_url_env: Vec<String>,
    #[serde(default)]
    pub retry_mode: Option<String>,
}

/// One provider/model route the lead may pick for a worker task.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkerModel {
    pub provider: String,
    pub model: String,
    /// Explicit reasoning level for this route; absent or blank means the
    /// model's own default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
}

impl WorkerModel {
    pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            model: model.into(),
            thinking: None,
        }
    }

    /// The stored level with surrounding whitespace removed; blank is default.
    pub fn thinking_level(&self) -> Option<&str> {
        self.thinking
            .as_deref()
            .map(str::trim)
            .filter(|level| !level.is_empty())
    }

    /// Whether both halves of the route are set.
    pub fn is_set(&self) -> bool {
        !self.provider.trim().is_empty() && !self.model.trim().is_empty()
    }
}

/// The provider shape returned to the two shells: never includes the key.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderView {
    pub id: String,
    pub display_name: String,
    pub base_url: String,
    pub models: Vec<ProviderModel>,
    pub builtin: bool,
    pub source: String,
    pub has_api_key: bool,
    /// True when a request can be formed (a resolvable API URL). A key is optional.
    pub ready: bool,
    pub env: Vec<String>,
    pub base_url_env: Vec<String>,
    pub retry_mode: Option<String>,
}

impl Provider {
    pub fn has_api_key(&self) -> bool {
        nonempty(&self.api_key).is_some()
    }

    pub fn view(&self) -> ProviderView {
        ProviderView {
            id: self.id.clone(),
            display_name: if self.display_name.trim().is_empty() {
                self.id.clone()
            } else {
                self.display_name.clone()
            },
            base_url: self.base_url.clone(),
            models: self.models.clone(),
            builtin: self.builtin,
            source: self.source.clone(),
            has_api_key: self.has_api_key(),
            ready: provider_ready(self),
            env: self.env.clone(),
            base_url_env: self.base_url_env.clone(),
            retry_mode: self.retry_mode.clone(),
        }
    }
}

/// Normalize a pasted API key. Dashboard copies often carry a BOM,
/// surrounding quotes, stray whitespace or a trailing newline; those bytes are
/// illegal in an `Authorization` header and `reqwest` only reports the opaque
/// "builder error". Remaining non-ASCII characters are rejected when the key
/// is used, not silently dropped.
pub fn sanitize_api_key(raw: &str) -> Option<String> {
    let filtered: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control() && *c != '\u{feff}')
        .collect();
    let key = filtered.trim_matches(|c: char| c == '"' || c == '\'' || c == '`');
    (!key.is_empty()).then(|| key.to_string())
}

/// The first non-empty environment value among `names`.
pub fn env_value(names: &[String]) -> Option<String> {
    names.iter().find_map(|name| {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        std::env::var(name)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Legacy single-provider fields. Read once during migration; new builds
    /// store everything in `providers` + `activeProvider` / `activeModel`.
    pub provider: Option<String>,
    pub model: Option<String>,
    pub api_key: Option<String>,
    pub base_url: Option<String>,
    pub providers: Vec<Provider>,
    pub active_provider: Option<String>,
    pub active_model: Option<String>,
    /// Provider/model routes the lead may hand to a worker task. Empty means
    /// the chat model is the only worker model.
    pub worker_models: Vec<WorkerModel>,
    pub workdir: Option<String>,
    pub thinking: Option<String>,
    /// Input-only flag: clear the saved effort so the model's default applies.
    /// Never persisted.
    #[serde(default)]
    pub clear_thinking: bool,
    /// `read-only` / `workspace-write` / `danger-full-access`.
    pub permission: Option<String>,
    /// Appearance preference: `light`, `dark` or `system`.
    pub theme: Option<String>,
    /// Palette id (`neutral`, `warm`, `forest`, `ocean`, `dusk`, `graphite`).
    pub palette: Option<String>,
    /// Interface language: `zh` or `en`.
    pub locale: Option<String>,
    /// What Enter / the send button do while the agent is busy: `queue` or
    /// `now`.
    pub busy_send: Option<String>,
    /// What the lead does after `dispatch_task`: `wait` for the workers to
    /// finish, or `continue` and hand the composer back immediately.
    pub after_dispatch: Option<String>,
    /// How dispatched tasks are scheduled: `parallel` runs different
    /// sub-agents at the same time, `serial` runs one task at a time and
    /// queues the rest. Absent means parallel.
    pub multi_task: Option<String>,
    /// What a start does with tasks an unclean shutdown left `running` or
    /// `waiting_user`: `continue` reopens each child session, `stop` marks
    /// them interrupted. Absent means stop.
    pub on_crash_tasks: Option<String>,
    /// How an interrupt treats a running worker: `message` asks it to wrap up,
    /// `stop` cancels the loop. Absent means stop.
    pub on_interrupt: Option<String>,
    /// How attached images reach the model: `tool` keeps every attachment as a
    /// path the model reads with `read_image`, `direct` inlines image bytes in
    /// the user message. Absent means tool.
    pub image_read: Option<String>,
    /// Global desktop screenshot accelerator, e.g. `Control+Alt+Shift+A`;
    /// absent means [`DEFAULT_SCREENSHOT_SHORTCUT`]. Browser shells ignore it.
    pub screenshot_shortcut: Option<String>,
    /// Transcript font size in px (12/13/14/15/16/18).
    pub font_size: Option<String>,
    /// Web search backend: `bocha`, `brave`, `deepseek`, `duckduckgo`, or empty
    /// for off. Stored in SQLite only when enabled.
    pub web_search_provider: Option<String>,
    /// `speed` / `balanced` / `quality`; absent means balanced.
    pub web_search_mode: Option<String>,
    /// Stored in SQLite only. Views reduce this to `webSearchHasKey`.
    pub web_search_api_key: Option<String>,
    /// Input-only flag: clear the saved search key instead of replacing it.
    /// Never persisted.
    #[serde(default)]
    pub web_search_clear_key: bool,
    /// Optional outbound proxy (`http://` or `socks5://`). Absent means no
    /// saved choice, so the process environment may supply a default; an
    /// explicitly saved empty string means direct.
    pub http_proxy: Option<String>,
    /// Worker-only per-task browser. Off by default.
    pub browser_enabled: Option<bool>,
    /// Start Chromium headless. Absent means true.
    pub browser_headless: Option<bool>,
    /// Use a system Chrome/Chromium instead of the bundled build; empty clears.
    pub browser_executable_path: Option<String>,
    /// Remember worker browser logins across tasks in xgrass's own profile.
    /// Absent means true.
    pub browser_persist_login: Option<bool>,
    /// Browser consent policy: `always` (default) or `ask`.
    pub browser_auto_approve: Option<String>,
    /// Browser origins the user chose "Always allow" for. JSON string array in
    /// SQLite; stable `scheme://host[:port]` values.
    pub browser_always_allow_origins: Vec<String>,
    /// Worker-only desktop control (CUA). Off by default.
    pub cua_enabled: Option<bool>,
    /// Second-level grant for real system keyboard/mouse actions. Off by default.
    pub cua_allow_system_input: Option<bool>,
    /// Desktop consent policy: `ask` (default) or `always`.
    pub cua_auto_approve: Option<String>,
    /// Stable application identities the user chose "Always allow" for. JSON
    /// string array in SQLite; pid suffixes are stripped.
    pub cua_always_allow_apps: Vec<String>,
    /// Show the live native preview of the window a task is operating.
    /// Missing means true; only effective while CUA itself is enabled.
    pub cua_show_preview: Option<bool>,
    /// Show native operation animations (window border, pointer, hints).
    /// Missing means true; only effective while CUA itself is enabled.
    pub cua_show_animations: Option<bool>,
    /// Chat-model context ceiling in K tokens (8–1024, step 1).
    pub context_size_k: Option<u32>,
    /// Worker-model context ceiling in K tokens (8–1024, step 1). Absent
    /// inherits the chat ceiling so an older single slider still applies.
    pub worker_context_size_k: Option<u32>,
    /// Work-details presentation: `compact`, `standard`, `detailed` or
    /// `verbose`; absent means compact.
    pub transcript_view: Option<String>,
    /// When a completed turn folds its process: `completion` or `next-input`;
    /// absent means completion.
    pub collapse_timing: Option<String>,
    /// Replies kept visible in a folded turn: `all` or `final`; absent means
    /// final.
    pub folded_replies: Option<String>,
    /// Whether code blocks start collapsed; absent means true.
    pub code_block_collapsed: Option<bool>,
    /// Whether the local thinking token/time budget is lifted so the model can
    /// run a long chain of thought. Absent means true. Obvious repetition
    /// loops are still interrupted.
    pub allow_unlimited_thinking: Option<bool>,
    /// Desktop file preview: `tab` (right-pane tab, default) or `dialog`.
    /// Mobile clients ignore this field.
    pub preview_mode: Option<String>,
    /// Where http(s) links open: `app` (a new tab in the built-in Browser,
    /// default) or `external` (system browser). In-app page clicks also open
    /// a new tab when this is `app`.
    pub link_open: Option<String>,
    /// AppPane width split ratio (0.25–0.75); absent means 0.5.
    pub app_split_ratio: Option<f64>,
    /// On-device TTS voice (mili-tts, zhima-tts, or lvdou-tts).
    pub tts_voice: Option<String>,
    /// JSON knobs + place FX applied after any catalog TTS synthesizes.
    pub tts_mix: Option<String>,
    /// Speak assistant replies with on-device TTS when a turn finishes.
    /// Absent means false. Derived from `auto_tts_model` when that is set.
    pub auto_tts: Option<bool>,
    /// Local Models catalog id used for auto-speak (`mili-tts`, `zhima-tts`,
    /// `lvdou-tts`). `off` (or absent with `auto_tts` false) disables it.
    pub auto_tts_model: Option<String>,
    /// Local Models catalog id used when starting voice input
    /// (`sensevoice-small`). `off` or absent means do not auto-start ASR.
    pub auto_asr_model: Option<String>,
    /// Send the composer draft when voice input stops. Absent means false.
    pub auto_asr_send: Option<bool>,
}

impl Settings {
    pub fn load(db: &Db) -> Result<Self, String> {
        db.load_settings()
    }

    pub fn save(db: &Db, settings: &Settings) -> Result<(), String> {
        db.save_settings(settings)
    }

    /// Overlay a patch on the stored values. Blank fields leave the current
    /// value untouched, which is how the composer keeps a saved API key when
    /// the password box is left empty.
    pub fn merge(&mut self, patch: Settings) {
        merge_field(&mut self.provider, patch.provider);
        merge_field(&mut self.model, patch.model);
        merge_field(&mut self.api_key, patch.api_key);
        merge_field(&mut self.base_url, patch.base_url);
        merge_field(&mut self.workdir, patch.workdir);
        merge_field(&mut self.thinking, patch.thinking);
        merge_field(
            &mut self.permission,
            patch.permission.and_then(|value| {
                let trimmed = value.trim();
                (!trimmed.is_empty()).then(|| SandboxMode::parse(trimmed).as_str().to_string())
            }),
        );
        merge_field(&mut self.theme, patch.theme);
        merge_field(
            &mut self.palette,
            patch
                .palette
                .and_then(|value| normalize_palette(&value).map(str::to_string)),
        );
        merge_field(&mut self.locale, patch.locale);
        if let Some(value) = nonempty(&patch.busy_send) {
            if matches!(value.as_str(), "queue" | "now") {
                self.busy_send = Some(value);
            }
        }
        if let Some(value) = nonempty(&patch.after_dispatch) {
            if matches!(value.as_str(), "wait" | "continue") {
                self.after_dispatch = Some(value);
            }
        }
        if let Some(value) = nonempty(&patch.multi_task) {
            if matches!(value.as_str(), "parallel" | "serial") {
                self.multi_task = Some(value);
            }
        }
        if let Some(value) = nonempty(&patch.on_crash_tasks) {
            if matches!(value.as_str(), "continue" | "stop") {
                self.on_crash_tasks = Some(value);
            }
        }
        if let Some(value) = nonempty(&patch.on_interrupt) {
            if matches!(value.as_str(), "message" | "stop") {
                self.on_interrupt = Some(value);
            }
        }
        if let Some(value) = nonempty(&patch.image_read) {
            if matches!(value.as_str(), "tool" | "direct") {
                self.image_read = Some(value);
            }
        }
        if let Some(value) = nonempty(&patch.screenshot_shortcut) {
            self.screenshot_shortcut = Some(value);
        }
        if let Some(value) = nonempty(&patch.font_size) {
            if let Ok(size) = value.parse::<u32>() {
                if matches!(size, 12 | 13 | 14 | 15 | 16 | 18) {
                    self.font_size = Some(size.to_string());
                }
            }
        }
        if let Some(value) = nonempty(&patch.transcript_view) {
            if matches!(
                value.as_str(),
                "compact" | "standard" | "detailed" | "verbose"
            ) {
                self.transcript_view = Some(value);
            }
        }
        if let Some(value) = nonempty(&patch.collapse_timing) {
            if matches!(value.as_str(), "completion" | "next-input") {
                self.collapse_timing = Some(value);
            }
        }
        if let Some(value) = nonempty(&patch.folded_replies) {
            if matches!(value.as_str(), "all" | "final") {
                self.folded_replies = Some(value);
            }
        }
        if let Some(v) = patch.code_block_collapsed {
            self.code_block_collapsed = Some(v);
        }
        if let Some(v) = patch.allow_unlimited_thinking {
            self.allow_unlimited_thinking = Some(v);
        }
        if let Some(value) = nonempty(&patch.preview_mode) {
            if matches!(value.as_str(), "tab" | "dialog") {
                self.preview_mode = Some(value);
            }
        }
        if let Some(value) = nonempty(&patch.link_open) {
            if matches!(value.as_str(), "external" | "app") {
                self.link_open = Some(value);
            }
        }
        if let Some(ratio) = patch.app_split_ratio {
            if ratio.is_finite() {
                self.app_split_ratio = Some(ratio.clamp(0.25, 0.75));
            }
        }
        if let Some(value) = nonempty(&patch.tts_voice) {
            if matches!(
                value.as_str(),
                "suqing"
                    | "linxi"
                    | "luchuan"
                    | "zhima"
                    | "lvdou"
                    | "robot"
                    | "child"
                    | "uncle"
                    | "elf"
                    | "drama"
                    | "cold"
                    | "crowd"
            ) {
                self.tts_voice = Some(value);
            }
        }
        if let Some(value) = nonempty(&patch.tts_mix) {
            self.tts_mix = Some(value);
        }
        if let Some(value) = nonempty(&patch.auto_tts_model) {
            self.auto_tts_model = persist_voice_catalog(&value, AUTO_TTS_MODELS);
            self.auto_tts = Some(self.auto_tts_model().is_some());
        } else if let Some(value) = patch.auto_tts {
            self.auto_tts = Some(value);
            self.auto_tts_model = Some(if value { "mili-tts" } else { "off" }.into());
        }
        if let Some(value) = nonempty(&patch.auto_asr_model) {
            self.auto_asr_model = persist_voice_catalog(&value, AUTO_ASR_MODELS);
        }
        if let Some(value) = patch.auto_asr_send {
            self.auto_asr_send = Some(value);
        }

        // Search settings need their own merge: `off` must erase the stored key
        // (unlike a blank field, which keeps it), and an explicit clear flag
        // erases the key while leaving the provider untouched.
        let mut provider_off = false;
        if let Some(raw) = patch.web_search_provider {
            match crate::web::normalize_provider(&raw) {
                Some(value) if value.is_empty() => {
                    self.web_search_provider = None;
                    provider_off = true;
                }
                Some(value) => self.web_search_provider = Some(value),
                None => {}
            }
        }
        if let Some(raw) = patch.web_search_mode {
            if let Some(value) = crate::web::normalize_mode(&raw) {
                self.web_search_mode = Some(value.as_str().to_string());
            }
        }
        if let Some(key) =
            nonempty(&patch.web_search_api_key).and_then(|key| sanitize_api_key(&key))
        {
            self.web_search_api_key = Some(key);
        }
        if patch.web_search_clear_key || provider_off {
            self.web_search_api_key = None;
        }

        // Unlike ordinary string patches, an explicit blank proxy erases the
        // saved value: the settings page's switch-off must mean direct.
        if let Some(raw) = patch.http_proxy {
            self.http_proxy = Some(raw.trim().to_string());
        }
        if let Some(value) = patch.browser_enabled {
            self.browser_enabled = Some(value);
        }
        if let Some(value) = patch.browser_headless {
            self.browser_headless = Some(value);
        }
        if let Some(raw) = patch.browser_executable_path {
            let trimmed = raw.trim();
            self.browser_executable_path = (!trimmed.is_empty()).then(|| trimmed.to_string());
        }
        if let Some(value) = patch.browser_persist_login {
            self.browser_persist_login = Some(value);
        }
        if let Some(value) = patch.cua_enabled {
            self.cua_enabled = Some(value);
        }
        if let Some(value) = patch.cua_allow_system_input {
            self.cua_allow_system_input = Some(value);
        }
        if let Some(value) = nonempty(&patch.browser_auto_approve) {
            if matches!(value.as_str(), "always" | "ask") {
                self.browser_auto_approve = Some(value);
            }
        }
        if let Some(value) = nonempty(&patch.cua_auto_approve) {
            if matches!(value.as_str(), "always" | "ask") {
                self.cua_auto_approve = Some(value);
            }
        }
        // Empty arrays mean "not in this patch" (serde default); the dedicated
        // revoke endpoints clear the persisted allow lists.
        if !patch.browser_always_allow_origins.is_empty() {
            self.browser_always_allow_origins =
                normalize_string_list(patch.browser_always_allow_origins);
        }
        if !patch.cua_always_allow_apps.is_empty() {
            self.cua_always_allow_apps = normalize_string_list(patch.cua_always_allow_apps);
        }
        if let Some(value) = patch.cua_show_preview {
            self.cua_show_preview = Some(value);
        }
        if let Some(value) = patch.cua_show_animations {
            self.cua_show_animations = Some(value);
        }
        if let Some(value) = patch.context_size_k {
            self.context_size_k = Some(normalize_context_size_k(value));
        }
        if let Some(value) = patch.worker_context_size_k {
            self.worker_context_size_k = Some(normalize_context_size_k(value));
        }
    }

    /// The effective chat-model context ceiling in K tokens, defaulting to 262.
    pub fn context_size_k(&self) -> u32 {
        normalize_context_size_k(
            self.context_size_k
                .unwrap_or(crate::provider_catalog::DEFAULT_CONTEXT_SIZE_K),
        )
    }

    /// The effective worker-model context ceiling in K tokens. Unset inherits
    /// the chat ceiling so a pre-split `contextSizeK` still covers workers.
    pub fn worker_context_size_k(&self) -> u32 {
        normalize_context_size_k(
            self.worker_context_size_k
                .unwrap_or_else(|| self.context_size_k()),
        )
    }

    /// The effective search provider name (`off` when disabled).
    pub fn web_search_provider_name(&self) -> &'static str {
        match self
            .web_search_provider
            .as_deref()
            .and_then(crate::web::normalize_provider)
            .as_deref()
        {
            Some("bocha") => "bocha",
            Some("brave") => "brave",
            Some("deepseek") => "deepseek",
            Some("duckduckgo") => "duckduckgo",
            _ => "off",
        }
    }

    /// The effective search mode name, defaulting to `balanced`.
    pub fn web_search_mode_name(&self) -> &'static str {
        self.web_search_mode
            .as_deref()
            .and_then(crate::web::normalize_mode)
            .map(|mode| mode.as_str())
            .unwrap_or("balanced")
    }

    pub fn web_search_has_key(&self) -> bool {
        nonempty(&self.web_search_api_key).is_some()
    }

    /// Whether the worker-only browser capability is enabled.
    pub fn browser_enabled(&self) -> bool {
        self.browser_enabled.unwrap_or(false)
    }

    /// Whether Chromium starts headless (default true).
    pub fn browser_headless(&self) -> bool {
        self.browser_headless.unwrap_or(true)
    }

    /// Optional system browser executable.
    pub fn browser_executable_path(&self) -> Option<&str> {
        self.browser_executable_path
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
    }

    /// Whether the worker browser remembers logins across tasks (default true).
    pub fn browser_persist_login(&self) -> bool {
        self.browser_persist_login.unwrap_or(true)
    }

    /// Whether the worker-only desktop (CUA) capability is enabled.
    pub fn cua_enabled(&self) -> bool {
        self.cua_enabled.unwrap_or(false)
    }

    /// Whether real system keyboard/mouse input is allowed. Always false when
    /// CUA itself is off.
    pub fn cua_allow_system_input(&self) -> bool {
        self.cua_enabled() && self.cua_allow_system_input.unwrap_or(false)
    }

    /// Live preview preference; missing means on, only effective with CUA.
    pub fn cua_show_preview(&self) -> bool {
        self.cua_enabled() && self.cua_show_preview.unwrap_or(true)
    }

    /// Native operation-animation preference; missing means on, only
    /// effective with CUA. Turning it off keeps static window/pointer borders.
    pub fn cua_show_animations(&self) -> bool {
        self.cua_enabled() && self.cua_show_animations.unwrap_or(true)
    }

    /// Browser consent policy, defaulting to `always` (no prompt).
    pub fn browser_auto_approve_name(&self) -> &'static str {
        match self.browser_auto_approve.as_deref() {
            Some("ask") => "ask",
            _ => "always",
        }
    }

    /// Desktop control consent policy, defaulting to `ask`.
    pub fn cua_auto_approve_name(&self) -> &'static str {
        match self.cua_auto_approve.as_deref() {
            Some("always") => "always",
            _ => "ask",
        }
    }

    /// The effective busy-send behavior, defaulting to `queue`.
    pub fn busy_send_name(&self) -> &'static str {
        match self.busy_send.as_deref() {
            Some("now") => "now",
            _ => "queue",
        }
    }

    /// The effective after-dispatch behavior, defaulting to `continue`.
    pub fn after_dispatch_name(&self) -> &'static str {
        match self.after_dispatch.as_deref() {
            Some("wait") => "wait",
            _ => "continue",
        }
    }

    /// The effective multi-task scheduling mode, defaulting to `parallel`.
    pub fn multi_task_name(&self) -> &'static str {
        match self.multi_task.as_deref() {
            Some("serial") => "serial",
            _ => "parallel",
        }
    }

    /// The effective crash-recovery behavior, defaulting to `stop`.
    pub fn on_crash_tasks_name(&self) -> &'static str {
        match self.on_crash_tasks.as_deref() {
            Some("continue") => "continue",
            _ => "stop",
        }
    }

    /// The effective interrupt behavior, defaulting to `stop`.
    pub fn on_interrupt_name(&self) -> &'static str {
        match self.on_interrupt.as_deref() {
            Some("message") => "message",
            _ => "stop",
        }
    }

    /// The effective image-reading mode, defaulting to `tool`.
    pub fn image_read_name(&self) -> &'static str {
        match self.image_read.as_deref() {
            Some("direct") => "direct",
            _ => "tool",
        }
    }

    /// The effective desktop screenshot accelerator, defaulting to
    /// [`DEFAULT_SCREENSHOT_SHORTCUT`].
    pub fn screenshot_shortcut_name(&self) -> &str {
        self.screenshot_shortcut
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(DEFAULT_SCREENSHOT_SHORTCUT)
    }

    /// The effective transcript font size, defaulting to 13 px.
    pub fn font_size_px(&self) -> u32 {
        self.font_size
            .as_deref()
            .and_then(|value| value.parse::<u32>().ok())
            .filter(|size| matches!(size, 12 | 13 | 14 | 15 | 16 | 18))
            .unwrap_or(13)
    }

    /// The effective work-details presentation, defaulting to `compact`.
    pub fn transcript_view_name(&self) -> &'static str {
        match self.transcript_view.as_deref() {
            Some("standard") => "standard",
            Some("detailed") => "detailed",
            Some("verbose") => "verbose",
            _ => "compact",
        }
    }

    /// When a completed turn folds its process, defaulting to `completion`.
    pub fn collapse_timing_name(&self) -> &'static str {
        match self.collapse_timing.as_deref() {
            Some("next-input") => "next-input",
            _ => "completion",
        }
    }

    /// Replies kept visible in a folded turn, defaulting to `final`.
    pub fn folded_replies_name(&self) -> &'static str {
        match self.folded_replies.as_deref() {
            Some("all") => "all",
            _ => "final",
        }
    }

    /// Whether code blocks start collapsed, defaulting to true.
    pub fn code_block_collapsed(&self) -> bool {
        self.code_block_collapsed.unwrap_or(true)
    }

    /// Desktop file preview layout: `tab` (default) or `dialog`. Mobile ignores this.
    pub fn preview_mode_name(&self) -> &'static str {
        match self.preview_mode.as_deref() {
            Some("dialog") => "dialog",
            _ => "tab",
        }
    }

    /// Where http(s) links open: `app` (default) or `external`.
    pub fn link_open_name(&self) -> &'static str {
        match self.link_open.as_deref() {
            Some("external") => "external",
            _ => "app",
        }
    }

    /// On-device TTS voice, defaulting to suqing.
    pub fn tts_voice_name(&self) -> &'static str {
        match self.tts_voice.as_deref() {
            Some("linxi") => "linxi",
            Some("luchuan") => "luchuan",
            Some("zhima") => "zhima",
            Some("lvdou") => "lvdou",
            Some("robot") => "robot",
            Some("child") => "child",
            Some("uncle") => "uncle",
            Some("elf") => "elf",
            Some("drama") => "drama",
            Some("cold") => "cold",
            Some("crowd") => "crowd",
            _ => "suqing",
        }
    }

    /// Speak assistant replies automatically; absent means off.
    pub fn auto_tts(&self) -> bool {
        self.auto_tts_model().is_some()
    }

    /// Catalog model used for auto-speak, or `None` when that is off.
    pub fn auto_tts_model(&self) -> Option<&'static str> {
        resolve_voice_catalog(
            self.auto_tts_model.as_deref(),
            AUTO_TTS_MODELS,
            self.auto_tts == Some(true),
            "mili-tts",
        )
    }

    pub fn auto_tts_model_name(&self) -> &'static str {
        self.auto_tts_model().unwrap_or("off")
    }

    /// Catalog model auto-started for the microphone, or `None` when off.
    pub fn auto_asr_model(&self) -> Option<&'static str> {
        resolve_voice_catalog(self.auto_asr_model.as_deref(), AUTO_ASR_MODELS, false, "")
    }

    pub fn auto_asr_model_name(&self) -> &'static str {
        self.auto_asr_model().unwrap_or("off")
    }

    /// Send the transcript when voice input stops; absent means off.
    pub fn auto_asr_send(&self) -> bool {
        self.auto_asr_send.unwrap_or(false)
    }

    /// Whether local thinking length/time caps are lifted, defaulting to true.
    /// Repetition detection stays on regardless.
    pub fn allow_unlimited_thinking(&self) -> bool {
        self.allow_unlimited_thinking.unwrap_or(true)
    }

    /// AppPane split ratio clamped to 25%–75%, defaulting to 50%.
    pub fn app_split_ratio_value(&self) -> f64 {
        self.app_split_ratio
            .filter(|ratio| ratio.is_finite())
            .map(|ratio| ratio.clamp(0.25, 0.75))
            .unwrap_or(0.5)
    }

    pub fn provider_views(&self) -> Vec<ProviderView> {
        self.providers.iter().map(Provider::view).collect()
    }

    pub fn provider(&self, id: &str) -> Option<&Provider> {
        self.providers.iter().find(|provider| provider.id == id)
    }

    /// The provider row and model the next request should use.
    ///
    /// A model id outside the provider's list is kept: the catalog only drives
    /// the picker, while a directly typed id is still sendable.
    pub fn active_model(&self) -> Option<(&Provider, &str)> {
        let id = self.active_provider.as_deref()?;
        let provider = self.provider(id)?;
        let model = self
            .active_model
            .as_deref()
            .filter(|model| !model.trim().is_empty())
            .or_else(|| provider.models.first().map(|entry| entry.id.as_str()))?;
        Some((provider, model))
    }

    /// The worker routes the user enabled, dropping blank entries and pairs
    /// whose provider no longer exists (a deleted route must not be dispatchable).
    pub fn configured_worker_models(&self) -> Vec<WorkerModel> {
        let mut seen = std::collections::HashSet::new();
        self.worker_models
            .iter()
            .filter_map(|entry| {
                let provider = entry.provider.trim();
                let model = entry.model.trim();
                if provider.is_empty() || model.is_empty() {
                    return None;
                }
                if self.provider(provider).is_none() {
                    return None;
                }
                if !seen.insert((provider.to_string(), model.to_string())) {
                    return None;
                }
                Some(WorkerModel {
                    provider: provider.to_string(),
                    model: model.to_string(),
                    thinking: entry.thinking_level().map(str::to_string),
                })
            })
            .collect()
    }

    /// Every route `read_work_models` and `dispatch_task` accept: the
    /// configured worker models plus the chat model.
    pub fn worker_model_choices(&self) -> Vec<WorkerModel> {
        let mut choices = self.configured_worker_models();
        if let Some((provider, model)) = self.active_model() {
            let chat = WorkerModel::new(provider.id.clone(), model);
            if !choices
                .iter()
                .any(|entry| entry.provider == chat.provider && entry.model == chat.model)
            {
                choices.push(chat);
            }
        }
        choices
    }

    /// Whether the lead may dispatch to this exact provider/model.
    pub fn allows_worker_route(&self, provider: &str, model: &str) -> bool {
        let provider = provider.trim();
        let model = model.trim();
        self.worker_model_choices()
            .iter()
            .any(|entry| entry.provider == provider && entry.model == model)
    }

    /// The model a task runs on when the lead did not name one: the first
    /// configured worker route, otherwise the chat model.
    pub fn fallback_worker_model(&self) -> Option<WorkerModel> {
        self.configured_worker_models()
            .into_iter()
            .next()
            .or_else(|| {
                self.active_model()
                    .map(|(provider, model)| WorkerModel::new(provider.id.clone(), model))
            })
    }

    /// Demote the old built-in DeepSeek row to a catalog entry and repair a
    /// missing active selection. An empty provider list is valid: the user
    /// adds routes from the catalog, and sending fails until one exists.
    /// Returns whether anything changed so the caller can persist it.
    pub fn migrate_providers(&mut self) -> bool {
        let mut changed = false;

        // Older built-in rows cannot be deleted and predate the environment
        // fallback fields. Demote them in place so the saved key, endpoint and
        // models survive; the user can then delete the row like any other.
        if let Some(provider) = self
            .providers
            .iter_mut()
            .find(|provider| provider.id == BUILTIN_PROVIDER_ID)
        {
            if provider.builtin || provider.source == "builtin" {
                provider.builtin = false;
                provider.source = "catalog".to_string();
                if provider.env.is_empty() {
                    provider.env = vec![
                        "DEEPSEEK_API_KEY".to_string(),
                        "XGRASS_API_KEY".to_string(),
                        "API_KEY".to_string(),
                    ];
                }
                if provider.base_url_env.is_empty() {
                    provider.base_url_env =
                        vec!["BASE_URL".to_string(), "XGRASS_BASE_URL".to_string()];
                }
                changed = true;
            }
        }

        if self.providers.is_empty() {
            // No provider is a valid state, so clear any selection left over
            // from a row the user removed.
            if self.active_provider.is_some() {
                self.active_provider = None;
                changed = true;
            }
            if self.active_model.is_some() {
                self.active_model = None;
                changed = true;
            }
        } else {
            let active_exists = self
                .active_provider
                .as_deref()
                .is_some_and(|id| self.provider(id).is_some());
            if !active_exists {
                if let Some(first) = self.providers.first() {
                    self.active_provider = Some(first.id.clone());
                    changed = true;
                }
            }

            // A model id outside the provider's list is intentional (the
            // picker lists the catalog, but a typed id is sendable), so only a
            // missing selection is repaired.
            let model_exists = self
                .active_model
                .as_deref()
                .is_some_and(|model| !model.trim().is_empty());
            if !model_exists {
                if let Some(model) = self
                    .active_provider
                    .as_deref()
                    .and_then(|id| self.provider(id))
                    .and_then(|provider| provider.models.first())
                    .map(|entry| entry.id.clone())
                {
                    self.active_model = Some(model);
                    changed = true;
                }
            }
        }

        // The old fields are now dead; a legacy single-provider row would have
        // been migrated into `providers` by an earlier build.
        for slot in [
            &mut self.provider,
            &mut self.model,
            &mut self.api_key,
            &mut self.base_url,
        ] {
            if slot.is_some() {
                *slot = None;
                changed = true;
            }
        }

        changed
    }

    /// Rebuild the route and profile for one stored provider/model pair.
    ///
    /// Compaction uses this to summarize with the model that last answered even
    /// after the active selection moved on. A deleted provider or unresolvable
    /// endpoint yields `None` so the caller can fall back to the current route.
    /// An empty API key is valid (local servers that do not authenticate).
    pub fn route_profile(
        &self,
        provider_id: &str,
        model_id: &str,
    ) -> Option<(ProviderRoute, ModelProfile)> {
        self.route_profile_capped(provider_id, model_id, self.context_size_k())
    }

    /// Same as [`Self::route_profile`], capped by the worker context slider.
    pub fn worker_route_profile(
        &self,
        provider_id: &str,
        model_id: &str,
    ) -> Option<(ProviderRoute, ModelProfile)> {
        self.route_profile_capped(provider_id, model_id, self.worker_context_size_k())
    }

    fn route_profile_capped(
        &self,
        provider_id: &str,
        model_id: &str,
        context_size_k: u32,
    ) -> Option<(ProviderRoute, ModelProfile)> {
        let model_id = model_id.trim();
        if model_id.is_empty() {
            return None;
        }
        let provider = self.provider(provider_id)?;
        let api_key = nonempty(&provider.api_key)
            .and_then(|key| sanitize_api_key(&key))
            .or_else(|| {
                env_value(provider_env_names(provider)).and_then(|key| sanitize_api_key(&key))
            })
            .unwrap_or_default();
        let base_url = resolve_base_url(provider, Some(model_id))?;
        let api = crate::provider_catalog::model_api(provider_id, model_id)
            .unwrap_or("openai-completions")
            .to_string();
        let entry = provider.models.iter().find(|entry| entry.id == model_id);
        let window = crate::provider_catalog::effective_context_window(
            entry.and_then(|entry| entry.context_window),
            entry.and_then(|entry| entry.detected_context_window),
            provider_id,
            model_id,
            context_size_k,
        );
        let max_tokens =
            crate::provider_catalog::effective_max_tokens(provider_id, model_id, window);
        Some((
            ProviderRoute {
                id: provider.id.clone(),
                api,
                base_url,
                api_key,
                headers: Vec::new(),
                retry_mode: provider.retry_mode.clone(),
            },
            ModelProfile {
                id: model_id.to_string(),
                context_window: Some(window),
                max_tokens: Some(max_tokens),
                supports_images: false,
                supports_reasoning: false,
            },
        ))
    }

    /// Apply the stored values (after the environment has been read).
    pub fn apply_to(&self, config: &mut Config) -> Result<(), String> {
        let active = self
            .active_provider
            .as_deref()
            .and_then(|id| self.provider(id));
        if let Some(provider) = active {
            config.provider = provider.id.clone();
            // Resolve the model before the URL: harness picks the endpoint from
            // the model's own catalog row when the provider has no overrides.
            let model = self
                .active_model
                .as_deref()
                .map(str::trim)
                .filter(|model| !model.is_empty())
                .map(str::to_string)
                .or_else(|| provider.models.first().map(|entry| entry.id.clone()))
                .or_else(|| {
                    crate::provider_catalog::default_model(&provider.id)
                        .map(|entry| entry.id.clone())
                });
            if let Some(model) = &model {
                config.model = model.clone();
            }
            // Saved URL > provider environment > model catalog > provider
            // default. The process-wide BASE_URL is only a last resort for a
            // route the generated catalog does not describe.
            config.base_url = resolve_base_url(provider, model.as_deref())
                .unwrap_or_else(|| config.base_url.clone());
            // A saved key wins; otherwise the provider's own environment
            // variables supply it. A provider must not inherit another
            // provider's credential. Pasting artifacts are stripped here so
            // the request header stays encodable.
            let env_names = provider_env_names(provider);
            config.api_key = nonempty(&provider.api_key)
                .and_then(|key| sanitize_api_key(&key))
                .or_else(|| env_value(env_names).and_then(|key| sanitize_api_key(&key)));
        } else {
            if let Some(value) = nonempty(&self.provider) {
                config.provider = value;
            }
            if let Some(value) = nonempty(&self.model) {
                config.model = value;
            }
            if let Some(value) = nonempty(&self.api_key).and_then(|key| sanitize_api_key(&key)) {
                config.api_key = Some(value);
            }
            if let Some(value) = nonempty(&self.base_url) {
                config.base_url = value;
            }
            config.reasoning_efforts = None;
            config.context_window = None;
            config.detected_context_window = None;
        }
        // The exact row's override travels with the request so the resolver
        // never has to read the settings again.
        if let Some(provider) = active {
            let entry = provider
                .models
                .iter()
                .find(|entry| entry.id == config.model);
            config.reasoning_efforts = entry.and_then(|entry| entry.reasoning_efforts.clone());
            config.context_window = entry.and_then(|entry| entry.context_window);
            config.detected_context_window = entry.and_then(|entry| entry.detected_context_window);
            config.retry_mode = provider.retry_mode.clone();
        } else {
            config.retry_mode = None;
        }
        // A saved proxy wins over the environment default. `Some("")` is an
        // explicit switch-off and therefore stays direct.
        if let Some(value) = &self.http_proxy {
            let value = value.trim();
            config.http_proxy = (!value.is_empty()).then(|| value.to_string());
        }
        if let Some(value) = nonempty(&self.workdir) {
            config.workdir = normalize_or_create_dir(Path::new(&value))?;
        }
        config.thinking_explicit = false;
        if let Some(value) = nonempty(&self.thinking) {
            if let Some(level) = parse_thinking(&value) {
                config.thinking = level;
                config.thinking_explicit = true;
            }
        }
        if let Some(value) = nonempty(&self.permission) {
            config.permission = SandboxMode::parse(&value);
        }
        config.web_search_provider = match self.web_search_provider_name() {
            "off" => String::new(),
            provider => provider.to_string(),
        };
        config.web_search_mode = self.web_search_mode_name().to_string();
        config.web_search_api_key =
            nonempty(&self.web_search_api_key).and_then(|key| sanitize_api_key(&key));
        config.context_size_k = self.context_size_k();
        config.browser_enabled = self.browser_enabled();
        config.browser_headless = self.browser_headless();
        config.browser_executable_path = self.browser_executable_path().map(str::to_string);
        config.cua_enabled = self.cua_enabled();
        config.cua_allow_system_input = self.cua_allow_system_input();
        Ok(())
    }
}

fn merge_field(target: &mut Option<String>, value: Option<String>) {
    if let Some(value) = nonempty(&value) {
        *target = Some(value);
    }
}

/// Validate a persisted or wire palette id.
pub fn normalize_palette(value: &str) -> Option<&'static str> {
    match value.trim() {
        "neutral" => Some("neutral"),
        "warm" => Some("warm"),
        "forest" => Some("forest"),
        "ocean" => Some("ocean"),
        "dusk" => Some("dusk"),
        "graphite" => Some("graphite"),
        _ => None,
    }
}

/// Effective palette id, normalizing unknown or missing values to `neutral`.
pub fn effective_palette(value: Option<&str>) -> &'static str {
    value.and_then(normalize_palette).unwrap_or("neutral")
}

/// Validate a persisted or wire theme preference.
pub fn normalize_theme(value: &str) -> Option<&'static str> {
    match value.trim() {
        "light" => Some("light"),
        "dark" => Some("dark"),
        "system" => Some("system"),
        _ => None,
    }
}

/// Effective theme preference. Unset or unknown values are dark, not system.
pub fn effective_theme(value: Option<&str>) -> &'static str {
    value.and_then(normalize_theme).unwrap_or("dark")
}

/// Clamp the context ceiling to the 8–1024 K range the settings field accepts.
fn normalize_context_size_k(value: u32) -> u32 {
    value.clamp(8, 1024)
}

/// Trim, drop blanks and dedupe a persisted identity list while keeping order.
fn normalize_string_list(values: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    values
        .into_iter()
        .filter_map(|value| {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        })
        .filter(|value| seen.insert(value.clone()))
        .collect()
}

/// The API-key environment names for a stored route. Rows written before the
/// catalog carried these lists fall back to the generated snapshot.
fn provider_env_names(provider: &Provider) -> &[String] {
    if provider.env.is_empty() {
        crate::provider_catalog::provider(&provider.id)
            .map(|entry| entry.env.as_slice())
            .unwrap_or(&[])
    } else {
        &provider.env
    }
}

/// The endpoint-building environment names, with the same catalog fallback as
/// [`provider_env_names`].
fn provider_base_url_env_names(provider: &Provider) -> &[String] {
    if provider.base_url_env.is_empty() {
        crate::provider_catalog::provider(&provider.id)
            .map(|entry| entry.base_url_env.as_slice())
            .unwrap_or(&[])
    } else {
        &provider.base_url_env
    }
}

/// Resolve the request endpoint in harness order: saved override, environment,
/// the model's catalog `baseUrl`, then the provider's `defaultBaseURL`.
fn provider_ready(provider: &Provider) -> bool {
    let model = provider.models.first().map(|entry| entry.id.as_str());
    resolve_base_url(provider, model).is_some()
}

fn resolve_base_url(provider: &Provider, model: Option<&str>) -> Option<String> {
    let saved = provider.base_url.trim();
    if !saved.is_empty() {
        return Some(saved.to_string());
    }
    if let Some(value) = env_value(provider_base_url_env_names(provider)) {
        return Some(value);
    }
    crate::provider_catalog::resolved_base_url(&provider.id, model.unwrap_or(""))
        .map(str::to_string)
}

fn nonempty(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

pub(crate) fn persist_voice_catalog(value: &str, allowed: &'static [&'static str]) -> Option<String> {
    let id = value.trim();
    if id.is_empty() || matches!(id, "off" | "none" | "false") {
        return Some("off".into());
    }
    if allowed.contains(&id) {
        Some(id.to_string())
    } else {
        Some("off".into())
    }
}

fn resolve_voice_catalog(
    stored: Option<&str>,
    allowed: &'static [&'static str],
    legacy_on: bool,
    legacy_id: &'static str,
) -> Option<&'static str> {
    match stored.map(str::trim).filter(|value| !value.is_empty()) {
        Some("off" | "none" | "false") => None,
        Some(id) => allowed.iter().copied().find(|item| *item == id),
        None if legacy_on => allowed.iter().copied().find(|item| *item == legacy_id),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ThinkingLevel;
    use serde_json::json;
    use std::path::PathBuf;
    use uuid::Uuid;

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("xgrass-settings-{}", Uuid::new_v4()))
    }

    #[test]
    fn unset_theme_defaults_to_dark_and_keeps_explicit_system() {
        assert_eq!(effective_theme(None), "dark");
        assert_eq!(effective_theme(Some("neon")), "dark");
        assert_eq!(effective_theme(Some("system")), "system");
        assert_eq!(effective_theme(Some("light")), "light");
        assert_eq!(effective_theme(Some("dark")), "dark");
    }

    #[test]
    fn auto_tts_model_migrates_legacy_bool_and_accepts_catalog_ids() {
        let mut settings = Settings::default();
        assert_eq!(settings.auto_tts_model(), None);
        assert!(!settings.auto_tts());
        settings.auto_tts = Some(true);
        assert_eq!(settings.auto_tts_model(), Some("mili-tts"));
        assert!(settings.auto_tts());
        settings.auto_tts_model = Some("zhima-tts".into());
        assert_eq!(settings.auto_tts_model(), Some("zhima-tts"));
        settings.auto_tts_model = Some("off".into());
        assert_eq!(settings.auto_tts_model(), None);
        assert!(!settings.auto_tts());
        settings.auto_asr_model = Some("sensevoice-small".into());
        assert_eq!(settings.auto_asr_model(), Some("sensevoice-small"));
        settings.auto_asr_model = Some("off".into());
        assert_eq!(settings.auto_asr_model(), None);
    }

    fn base_config(dir: &Path) -> Config {
        Config {
            provider: "env-provider".into(),
            api_key: Some("env-key".into()),
            base_url: "https://env.example".into(),
            model: "env-model".into(),
            thinking: ThinkingLevel::Off,
            thinking_explicit: false,
            reasoning_efforts: None,
            context_window: None,
            detected_context_window: None,
            permission: SandboxMode::default(),
            workdir: dir.to_path_buf(),
            data_dir: dir.join("data"),
            apps_root: None,
            port: 0,
            web_search_provider: String::new(),
            web_search_mode: "balanced".into(),
            web_search_api_key: None,
            browser_enabled: false,
            browser_headless: true,
            browser_executable_path: None,
            cua_enabled: false,
            cua_allow_system_input: false,
            context_size_k: 262,
            http_proxy: None,
            retry_mode: None,
            embedded_root: None,
        }
    }

    #[test]
    fn provider_model_reasoning_efforts_round_trip() {
        let model = ProviderModel {
            id: "m".into(),
            name: "M".into(),
            reasoning_efforts: Some(crate::reasoning::ModelReasoningEfforts::Levels(
                std::collections::BTreeMap::from([
                    ("off".to_string(), None),
                    ("high".to_string(), Some("ultra".to_string())),
                ]),
            )),
            context_window: Some(262_144),
            detected_context_window: Some(131_072),
        };
        let json = serde_json::to_value(&model).unwrap();
        assert_eq!(json["reasoningEfforts"]["high"], "ultra");
        assert!(json["reasoningEfforts"]["off"].is_null());
        let back: ProviderModel = serde_json::from_value(json).unwrap();
        assert_eq!(back, model);

        let disabled: ProviderModel =
            serde_json::from_value(json!({ "id": "m", "name": "M", "reasoningEfforts": false }))
                .unwrap();
        assert_eq!(
            disabled.reasoning_efforts,
            Some(crate::reasoning::ModelReasoningEfforts::Disabled(false))
        );

        let absent: ProviderModel =
            serde_json::from_value(json!({ "id": "m", "name": "M" })).unwrap();
        assert!(absent.reasoning_efforts.is_none());
    }

    #[test]
    fn saved_provider_overrides_the_environment() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        let settings = Settings {
            providers: vec![Provider {
                id: "saved".into(),
                display_name: "Saved".into(),
                base_url: "https://saved.example".into(),
                api_key: Some("saved-key".into()),
                models: vec![ProviderModel {
                    id: "saved-model".into(),
                    name: "Saved Model".into(),
                    reasoning_efforts: None,
                    context_window: None,
                    detected_context_window: None,
                }],
                builtin: false,
                source: "catalog".into(),
                ..Provider::default()
            }],
            active_provider: Some("saved".into()),
            active_model: Some("saved-model".into()),
            thinking: Some("high".into()),
            theme: Some("dark".into()),
            palette: Some("forest".into()),
            ..Settings::default()
        };
        Settings::save(&db, &settings).unwrap();

        let mut config = base_config(&dir);
        Settings::load(&db).unwrap().apply_to(&mut config).unwrap();
        assert_eq!(config.provider, "saved");
        assert_eq!(config.model, "saved-model");
        assert_eq!(config.base_url, "https://saved.example");
        assert_eq!(config.api_key.as_deref(), Some("saved-key"));
        assert_eq!(config.thinking, ThinkingLevel::High);

        let reloaded = Settings::load(&db).unwrap();
        assert_eq!(reloaded.providers.len(), 1);
        assert!(reloaded.providers[0].has_api_key());
        assert_eq!(reloaded.theme.as_deref(), Some("dark"));
        assert_eq!(reloaded.palette.as_deref(), Some("forest"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_provider_list_is_legal_and_not_repopulated() {
        let mut settings = Settings::default();
        assert!(!settings.migrate_providers());
        assert!(settings.providers.is_empty());
        assert!(settings.active_provider.is_none());
        assert!(settings.active_model.is_none());

        // A removed row may leave a stale selection behind; migration clears it
        // instead of inventing a provider.
        let mut settings = Settings {
            model: Some("legacy-model".into()),
            api_key: Some("legacy-key".into()),
            base_url: Some("https://legacy.example".into()),
            active_provider: Some(BUILTIN_PROVIDER_ID.into()),
            active_model: Some("legacy-model".into()),
            ..Settings::default()
        };
        assert!(settings.migrate_providers());
        assert!(settings.providers.is_empty());
        assert!(settings.active_provider.is_none());
        assert!(settings.active_model.is_none());
        assert!(settings.model.is_none());
        assert!(settings.api_key.is_none());
        assert!(settings.base_url.is_none());
    }

    #[test]
    fn legacy_builtin_deepseek_is_demoted_to_catalog() {
        let mut settings = Settings {
            providers: vec![Provider {
                id: BUILTIN_PROVIDER_ID.into(),
                display_name: "DeepSeek".into(),
                base_url: "https://legacy.example".into(),
                api_key: Some("legacy-key".into()),
                models: vec![ProviderModel {
                    id: "legacy-model".into(),
                    name: "Legacy Model".into(),
                    reasoning_efforts: None,
                    context_window: None,
                    detected_context_window: None,
                }],
                builtin: true,
                source: "builtin".into(),
                ..Provider::default()
            }],
            active_provider: Some(BUILTIN_PROVIDER_ID.into()),
            active_model: Some("legacy-model".into()),
            ..Settings::default()
        };
        assert!(settings.migrate_providers());
        let provider = &settings.providers[0];
        assert_eq!(provider.id, BUILTIN_PROVIDER_ID);
        assert!(!provider.builtin);
        assert_eq!(provider.source, "catalog");
        // The stored route survives; only the built-in protection is removed.
        assert_eq!(provider.base_url, "https://legacy.example");
        assert_eq!(provider.api_key.as_deref(), Some("legacy-key"));
        assert_eq!(provider.models[0].id, "legacy-model");
        assert_eq!(settings.active_provider.as_deref(), Some("deepseek"));
        assert_eq!(settings.active_model.as_deref(), Some("legacy-model"));

        // A second run is stable.
        assert!(!settings.migrate_providers());
    }

    #[test]
    fn unlisted_active_model_is_kept_and_an_empty_catalog_still_applies() {
        let dir = temp_dir();
        let mut config = base_config(&dir);
        let settings = Settings {
            providers: vec![Provider {
                id: "gateway".into(),
                display_name: "Gateway".into(),
                base_url: "https://gateway.example/v1".into(),
                api_key: Some("saved-key".into()),
                models: vec![],
                builtin: false,
                source: "custom".into(),
                ..Provider::default()
            }],
            active_provider: Some("gateway".into()),
            active_model: Some("typed-outside-catalog".into()),
            ..Settings::default()
        };
        settings.apply_to(&mut config).unwrap();
        assert_eq!(config.provider, "gateway");
        assert_eq!(config.base_url, "https://gateway.example/v1");
        assert_eq!(config.model, "typed-outside-catalog");
        assert_eq!(config.api_key.as_deref(), Some("saved-key"));
    }

    #[test]
    fn env_value_skips_blank_and_missing_names() {
        std::env::set_var("XGRASS_TEST_ENV_PRESENT", "  token  ");
        std::env::set_var("XGRASS_TEST_ENV_BLANK", "   ");
        std::env::remove_var("XGRASS_TEST_ENV_ABSENT");
        assert_eq!(
            env_value(&[
                "XGRASS_TEST_ENV_BLANK".into(),
                "XGRASS_TEST_ENV_PRESENT".into(),
            ]),
            Some("token".into())
        );
        assert!(env_value(&["XGRASS_TEST_ENV_ABSENT".into()]).is_none());
        std::env::remove_var("XGRASS_TEST_ENV_PRESENT");
        std::env::remove_var("XGRASS_TEST_ENV_BLANK");
    }

    #[test]
    fn permission_defaults_to_workspace_write_and_normalizes_patches() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let mut config = base_config(&dir);
        assert_eq!(config.permission, SandboxMode::WorkspaceWrite);

        let mut settings = Settings::default();
        settings.merge(Settings {
            permission: Some("bogus".into()),
            ..Settings::default()
        });
        assert_eq!(settings.permission.as_deref(), Some("workspace-write"));

        settings.merge(Settings {
            permission: Some("read-only".into()),
            ..Settings::default()
        });
        settings.apply_to(&mut config).unwrap();
        assert_eq!(config.permission, SandboxMode::ReadOnly);

        // A blank patch keeps the stored mode (like every other string patch).
        settings.merge(Settings {
            permission: Some("  ".into()),
            ..Settings::default()
        });
        assert_eq!(settings.permission.as_deref(), Some("read-only"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn context_size_merges_clamps_and_applies() {
        let mut settings = Settings::default();
        assert_eq!(settings.context_size_k(), 262);

        settings.merge(Settings {
            context_size_k: Some(64),
            ..Settings::default()
        });
        assert_eq!(settings.context_size_k(), 64);

        // Below the picker floor and above its ceiling both clamp.
        settings.merge(Settings {
            context_size_k: Some(1),
            ..Settings::default()
        });
        assert_eq!(settings.context_size_k(), 8);
        settings.merge(Settings {
            context_size_k: Some(5_000),
            ..Settings::default()
        });
        assert_eq!(settings.context_size_k(), 1024);
        // Values are no longer snapped to an 8 K grid, so 262 stays 262.
        settings.merge(Settings {
            context_size_k: Some(262),
            ..Settings::default()
        });
        assert_eq!(settings.context_size_k(), 262);
        settings.merge(Settings {
            context_size_k: Some(12),
            ..Settings::default()
        });
        assert_eq!(settings.context_size_k(), 12);

        let dir = temp_dir();
        let mut config = base_config(&dir);
        settings.apply_to(&mut config).unwrap();
        assert_eq!(config.context_size_k, 12);
    }

    #[test]
    fn worker_context_size_inherits_chat_until_set() {
        let mut settings = Settings::default();
        assert_eq!(settings.worker_context_size_k(), 262);

        settings.merge(Settings {
            context_size_k: Some(64),
            ..Settings::default()
        });
        assert_eq!(settings.worker_context_size_k(), 64);

        settings.merge(Settings {
            worker_context_size_k: Some(128),
            ..Settings::default()
        });
        assert_eq!(settings.context_size_k(), 64);
        assert_eq!(settings.worker_context_size_k(), 128);

        settings.merge(Settings {
            worker_context_size_k: Some(1),
            ..Settings::default()
        });
        assert_eq!(settings.worker_context_size_k(), 8);
    }

    #[test]
    fn busy_send_and_font_size_merge_with_valid_values() {
        let mut settings = Settings::default();
        assert_eq!(settings.busy_send_name(), "queue");
        assert_eq!(settings.font_size_px(), 13);

        settings.merge(Settings {
            busy_send: Some("now".into()),
            font_size: Some("16".into()),
            ..Settings::default()
        });
        assert_eq!(settings.busy_send_name(), "now");
        assert_eq!(settings.font_size_px(), 16);

        // Unknown options keep the previous value.
        settings.merge(Settings {
            busy_send: Some("later".into()),
            font_size: Some("17".into()),
            ..Settings::default()
        });
        assert_eq!(settings.busy_send_name(), "now");
        assert_eq!(settings.font_size_px(), 16);
    }

    #[test]
    fn multi_task_defaults_to_parallel_and_accepts_serial() {
        let mut settings = Settings::default();
        assert_eq!(settings.multi_task_name(), "parallel");

        settings.merge(Settings {
            multi_task: Some("serial".into()),
            ..Settings::default()
        });
        assert_eq!(settings.multi_task_name(), "serial");

        // An unknown value is ignored and keeps the saved choice.
        settings.merge(Settings {
            multi_task: Some("bogus".into()),
            ..Settings::default()
        });
        assert_eq!(settings.multi_task_name(), "serial");

        settings.merge(Settings {
            multi_task: Some("parallel".into()),
            ..Settings::default()
        });
        assert_eq!(settings.multi_task_name(), "parallel");
    }

    #[test]
    fn after_dispatch_defaults_to_continue_and_accepts_wait() {
        let mut settings = Settings::default();
        assert_eq!(settings.after_dispatch_name(), "continue");

        settings.merge(Settings {
            after_dispatch: Some("wait".into()),
            ..Settings::default()
        });
        assert_eq!(settings.after_dispatch_name(), "wait");

        // Unknown options keep the previous value.
        settings.merge(Settings {
            after_dispatch: Some("stop".into()),
            ..Settings::default()
        });
        assert_eq!(settings.after_dispatch_name(), "wait");

        settings.merge(Settings {
            after_dispatch: Some("continue".into()),
            ..Settings::default()
        });
        assert_eq!(settings.after_dispatch_name(), "continue");
    }

    #[test]
    fn on_crash_tasks_defaults_to_stop_and_accepts_continue() {
        let mut settings = Settings::default();
        assert_eq!(settings.on_crash_tasks_name(), "stop");

        settings.merge(Settings {
            on_crash_tasks: Some("continue".into()),
            ..Settings::default()
        });
        assert_eq!(settings.on_crash_tasks_name(), "continue");

        // Unknown options keep the previous value.
        settings.merge(Settings {
            on_crash_tasks: Some("resume".into()),
            ..Settings::default()
        });
        assert_eq!(settings.on_crash_tasks_name(), "continue");

        settings.merge(Settings {
            on_crash_tasks: Some("stop".into()),
            ..Settings::default()
        });
        assert_eq!(settings.on_crash_tasks_name(), "stop");
    }

    #[test]
    fn worker_models_fall_back_to_the_chat_model_and_drop_deleted_providers() {
        let provider = Provider {
            id: "p".into(),
            display_name: "Provider".into(),
            base_url: "https://p.example/v1".into(),
            models: vec![
                ProviderModel {
                    id: "chat".into(),
                    name: "Chat".into(),
                    ..ProviderModel::default()
                },
                ProviderModel {
                    id: "fast".into(),
                    name: "Fast".into(),
                    ..ProviderModel::default()
                },
            ],
            source: "custom".into(),
            ..Provider::default()
        };
        let mut settings = Settings {
            providers: vec![provider],
            active_provider: Some("p".into()),
            active_model: Some("chat".into()),
            ..Settings::default()
        };

        // No worker selection: the chat model is the only worker route.
        assert!(settings.configured_worker_models().is_empty());
        assert_eq!(
            settings.worker_model_choices(),
            vec![WorkerModel::new("p", "chat")]
        );
        let fallback = settings.fallback_worker_model().expect("chat fallback");
        assert_eq!(
            (fallback.provider.as_str(), fallback.model.as_str()),
            ("p", "chat")
        );
        assert!(settings.allows_worker_route("p", "chat"));
        assert!(!settings.allows_worker_route("p", "fast"));

        // A deleted provider is not dispatchable, and chat stays available.
        settings.worker_models = vec![
            WorkerModel::new("p", "fast"),
            WorkerModel::new("gone", "m"),
            WorkerModel::new("p", "chat"),
        ];
        assert_eq!(
            settings.configured_worker_models(),
            vec![WorkerModel::new("p", "fast"), WorkerModel::new("p", "chat")]
        );
        assert_eq!(
            settings
                .fallback_worker_model()
                .expect("first worker")
                .model,
            "fast"
        );
        assert!(settings.allows_worker_route("p", "fast"));
        assert!(!settings.allows_worker_route("gone", "m"));
        // The chat route is not repeated in the choices list.
        assert_eq!(
            settings.worker_model_choices(),
            settings.configured_worker_models()
        );

        // A stored level survives normalization, and a blank one is default.
        settings.worker_models = vec![WorkerModel {
            provider: " p ".into(),
            model: " fast ".into(),
            thinking: Some(" high ".into()),
        }];
        let configured = settings.configured_worker_models();
        assert_eq!(
            configured,
            vec![WorkerModel {
                provider: "p".into(),
                model: "fast".into(),
                thinking: Some("high".into()),
            }]
        );
        assert_eq!(
            settings
                .fallback_worker_model()
                .and_then(|entry| entry.thinking),
            Some("high".into())
        );
        settings.worker_models[0].thinking = Some("   ".into());
        assert!(settings.configured_worker_models()[0].thinking.is_none());
    }

    #[test]
    fn on_interrupt_defaults_to_stop_and_accepts_message() {
        let mut settings = Settings::default();
        assert_eq!(settings.on_interrupt_name(), "stop");

        settings.merge(Settings {
            on_interrupt: Some("message".into()),
            ..Settings::default()
        });
        assert_eq!(settings.on_interrupt_name(), "message");

        // Unknown options keep the previous value.
        settings.merge(Settings {
            on_interrupt: Some("wait".into()),
            ..Settings::default()
        });
        assert_eq!(settings.on_interrupt_name(), "message");

        settings.merge(Settings {
            on_interrupt: Some("stop".into()),
            ..Settings::default()
        });
        assert_eq!(settings.on_interrupt_name(), "stop");
    }

    #[test]
    fn image_read_defaults_to_tool_and_accepts_direct() {
        let mut settings = Settings::default();
        assert_eq!(settings.image_read_name(), "tool");

        settings.merge(Settings {
            image_read: Some("direct".into()),
            ..Settings::default()
        });
        assert_eq!(settings.image_read_name(), "direct");

        // Unknown options keep the previous value.
        settings.merge(Settings {
            image_read: Some("inline".into()),
            ..Settings::default()
        });
        assert_eq!(settings.image_read_name(), "direct");

        settings.merge(Settings {
            image_read: Some("tool".into()),
            ..Settings::default()
        });
        assert_eq!(settings.image_read_name(), "tool");
    }

    #[test]
    fn screenshot_shortcut_defaults_and_ignores_blank_values() {
        let mut settings = Settings::default();
        assert_eq!(
            settings.screenshot_shortcut_name(),
            crate::settings::DEFAULT_SCREENSHOT_SHORTCUT
        );

        settings.merge(Settings {
            screenshot_shortcut: Some("Control+Shift+S".into()),
            ..Settings::default()
        });
        assert_eq!(settings.screenshot_shortcut_name(), "Control+Shift+S");

        settings.merge(Settings {
            screenshot_shortcut: Some("   ".into()),
            ..Settings::default()
        });
        assert_eq!(settings.screenshot_shortcut_name(), "Control+Shift+S");
    }

    #[test]
    fn transcript_display_settings_merge_with_valid_values() {
        let mut settings = Settings::default();
        assert_eq!(settings.transcript_view_name(), "compact");
        assert_eq!(settings.collapse_timing_name(), "completion");
        assert_eq!(settings.folded_replies_name(), "final");

        settings.merge(Settings {
            transcript_view: Some("verbose".into()),
            collapse_timing: Some("next-input".into()),
            folded_replies: Some("final".into()),
            ..Settings::default()
        });
        assert_eq!(settings.transcript_view_name(), "verbose");
        assert_eq!(settings.collapse_timing_name(), "next-input");
        assert_eq!(settings.folded_replies_name(), "final");

        // Unknown options keep the previous value instead of persisting junk.
        settings.merge(Settings {
            transcript_view: Some("maximal".into()),
            collapse_timing: Some("later".into()),
            folded_replies: Some("none".into()),
            ..Settings::default()
        });
        assert_eq!(settings.transcript_view_name(), "verbose");
        assert_eq!(settings.collapse_timing_name(), "next-input");
        assert_eq!(settings.folded_replies_name(), "final");
    }

    #[test]
    fn code_block_collapsed_round_trips_and_defaults_to_true() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();

        let mut settings = Settings::default();
        assert!(settings.code_block_collapsed());
        Settings::save(&db, &settings).unwrap();
        assert!(Settings::load(&db).unwrap().code_block_collapsed());

        settings.merge(Settings {
            code_block_collapsed: Some(false),
            ..Settings::default()
        });
        assert!(!settings.code_block_collapsed());
        Settings::save(&db, &settings).unwrap();
        let mut loaded = Settings::load(&db).unwrap();
        assert_eq!(loaded.code_block_collapsed, Some(false));
        assert!(!loaded.code_block_collapsed());

        // A patch without the field leaves the stored choice untouched.
        loaded.merge(Settings::default());
        assert_eq!(loaded.code_block_collapsed, Some(false));
        loaded.merge(Settings {
            code_block_collapsed: Some(true),
            ..Settings::default()
        });
        assert_eq!(loaded.code_block_collapsed, Some(true));
        assert!(loaded.code_block_collapsed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preview_mode_round_trips_and_defaults_to_tab() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();

        let mut settings = Settings::default();
        assert_eq!(settings.preview_mode_name(), "tab");
        Settings::save(&db, &settings).unwrap();
        assert_eq!(Settings::load(&db).unwrap().preview_mode_name(), "tab");

        settings.merge(Settings {
            preview_mode: Some("dialog".into()),
            ..Settings::default()
        });
        assert_eq!(settings.preview_mode_name(), "dialog");
        Settings::save(&db, &settings).unwrap();
        let mut loaded = Settings::load(&db).unwrap();
        assert_eq!(loaded.preview_mode.as_deref(), Some("dialog"));
        assert_eq!(loaded.preview_mode_name(), "dialog");

        loaded.merge(Settings::default());
        assert_eq!(loaded.preview_mode_name(), "dialog");
        loaded.merge(Settings {
            preview_mode: Some("tab".into()),
            ..Settings::default()
        });
        assert_eq!(loaded.preview_mode_name(), "tab");
        loaded.merge(Settings {
            preview_mode: Some("modal".into()),
            ..Settings::default()
        });
        assert_eq!(loaded.preview_mode_name(), "tab");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn link_open_round_trips_and_defaults_to_app() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();

        let mut settings = Settings::default();
        assert_eq!(settings.link_open_name(), "app");
        Settings::save(&db, &settings).unwrap();
        assert_eq!(Settings::load(&db).unwrap().link_open_name(), "app");

        settings.merge(Settings {
            link_open: Some("external".into()),
            ..Settings::default()
        });
        assert_eq!(settings.link_open_name(), "external");
        Settings::save(&db, &settings).unwrap();
        let mut loaded = Settings::load(&db).unwrap();
        assert_eq!(loaded.link_open.as_deref(), Some("external"));
        assert_eq!(loaded.link_open_name(), "external");

        loaded.merge(Settings::default());
        assert_eq!(loaded.link_open_name(), "external");
        loaded.merge(Settings {
            link_open: Some("app".into()),
            ..Settings::default()
        });
        assert_eq!(loaded.link_open_name(), "app");
        loaded.merge(Settings {
            link_open: Some("popup".into()),
            ..Settings::default()
        });
        assert_eq!(loaded.link_open_name(), "app");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn allow_unlimited_thinking_round_trips_and_defaults_to_true() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();

        let mut settings = Settings::default();
        assert!(settings.allow_unlimited_thinking());
        Settings::save(&db, &settings).unwrap();
        assert!(Settings::load(&db).unwrap().allow_unlimited_thinking());

        settings.merge(Settings {
            allow_unlimited_thinking: Some(false),
            ..Settings::default()
        });
        assert!(!settings.allow_unlimited_thinking());
        Settings::save(&db, &settings).unwrap();
        let mut loaded = Settings::load(&db).unwrap();
        assert_eq!(loaded.allow_unlimited_thinking, Some(false));
        assert!(!loaded.allow_unlimited_thinking());

        loaded.merge(Settings::default());
        assert_eq!(loaded.allow_unlimited_thinking, Some(false));
        loaded.merge(Settings {
            allow_unlimited_thinking: Some(true),
            ..Settings::default()
        });
        assert_eq!(loaded.allow_unlimited_thinking, Some(true));
        assert!(loaded.allow_unlimited_thinking());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn proxy_setting_overrides_the_environment_and_blank_means_direct() {
        let dir = temp_dir();
        let mut config = base_config(&dir);
        config.http_proxy = Some("http://env.example:8080".into());

        let mut settings = Settings::default();
        settings.merge(Settings {
            http_proxy: Some("  socks5://127.0.0.1:1080 ".into()),
            ..Settings::default()
        });
        assert_eq!(
            settings.http_proxy.as_deref(),
            Some("socks5://127.0.0.1:1080")
        );
        settings.apply_to(&mut config).unwrap();
        assert_eq!(
            config.http_proxy.as_deref(),
            Some("socks5://127.0.0.1:1080")
        );

        // The switch-off state is stored as an empty string and disables the
        // environment default too.
        settings.merge(Settings {
            http_proxy: Some("   ".into()),
            ..Settings::default()
        });
        assert_eq!(settings.http_proxy.as_deref(), Some(""));
        settings.apply_to(&mut config).unwrap();
        assert!(config.http_proxy.is_none());
    }

    #[test]
    fn provider_retry_mode_reaches_the_request_config() {
        let dir = temp_dir();
        let mut config = base_config(&dir);
        let settings = Settings {
            providers: vec![Provider {
                id: "gw".into(),
                display_name: "Gateway".into(),
                base_url: "https://gw.example/v1".into(),
                api_key: Some("sk-test".into()),
                retry_mode: Some("always".into()),
                ..Provider::default()
            }],
            active_provider: Some("gw".into()),
            active_model: Some("m".into()),
            ..Settings::default()
        };
        settings.apply_to(&mut config).unwrap();
        assert_eq!(config.retry_mode.as_deref(), Some("always"));
    }

    #[test]
    fn blank_provider_base_url_uses_its_environment_endpoint() {
        std::env::set_var(
            "XGRASS_TEST_PROVIDER_BASE_URL",
            "  https://env-route.example/v1  ",
        );
        let dir = temp_dir();
        let mut config = base_config(&dir);
        let settings = Settings {
            providers: vec![Provider {
                id: "env-route".into(),
                display_name: "Env Route".into(),
                base_url: String::new(),
                api_key: Some("saved-key".into()),
                models: vec![],
                source: "catalog".into(),
                base_url_env: vec!["XGRASS_TEST_PROVIDER_BASE_URL".into()],
                ..Provider::default()
            }],
            active_provider: Some("env-route".into()),
            active_model: Some("env-model".into()),
            ..Settings::default()
        };
        settings.apply_to(&mut config).unwrap();
        // The provider's own endpoint beats the process-wide BASE_URL.
        assert_eq!(config.base_url, "https://env-route.example/v1");
        std::env::remove_var("XGRASS_TEST_PROVIDER_BASE_URL");
    }

    #[test]
    fn blank_catalog_url_resolves_the_model_endpoint() {
        let dir = temp_dir();
        let mut config = base_config(&dir);
        let settings = Settings {
            providers: vec![Provider {
                id: "opencode-go".into(),
                display_name: "opencode-go".into(),
                base_url: String::new(),
                api_key: Some("sk-test".into()),
                models: vec![],
                source: "catalog".into(),
                ..Provider::default()
            }],
            active_provider: Some("opencode-go".into()),
            active_model: Some("deepseek-v4.1-flash".into()),
            ..Settings::default()
        };
        settings.apply_to(&mut config).unwrap();
        assert_eq!(
            config.base_url,
            "https://opencode.ai/inference/go/openai/v1"
        );
        assert_eq!(config.model, "deepseek-v4.1-flash");
    }

    #[test]
    fn saved_provider_url_overrides_the_model_endpoint() {
        let dir = temp_dir();
        let mut config = base_config(&dir);
        let settings = Settings {
            providers: vec![Provider {
                id: "opencode-go".into(),
                display_name: "opencode-go".into(),
                base_url: "https://proxy.example/v1".into(),
                api_key: Some("sk-test".into()),
                models: vec![],
                source: "catalog".into(),
                ..Provider::default()
            }],
            active_provider: Some("opencode-go".into()),
            active_model: Some("deepseek-v4.1-flash".into()),
            ..Settings::default()
        };
        settings.apply_to(&mut config).unwrap();
        assert_eq!(config.base_url, "https://proxy.example/v1");
    }

    #[test]
    fn provider_default_url_resolves_without_a_model_endpoint() {
        let dir = temp_dir();
        let mut config = base_config(&dir);
        let settings = Settings {
            providers: vec![Provider {
                id: "deepseek".into(),
                display_name: "DeepSeek".into(),
                base_url: String::new(),
                api_key: Some("sk-test".into()),
                models: vec![],
                source: "catalog".into(),
                ..Provider::default()
            }],
            active_provider: Some("deepseek".into()),
            active_model: Some("typed-outside-the-catalog".into()),
            ..Settings::default()
        };
        settings.apply_to(&mut config).unwrap();
        assert_eq!(config.base_url, "https://api.deepseek.com");
    }

    #[test]
    fn catalog_route_unknown_model_still_resolves_an_endpoint() {
        let dir = temp_dir();
        let mut config = base_config(&dir);
        let settings = Settings {
            providers: vec![Provider {
                id: "opencode-go".into(),
                display_name: "opencode-go".into(),
                base_url: String::new(),
                api_key: Some("sk-test".into()),
                models: vec![],
                source: "catalog".into(),
                ..Provider::default()
            }],
            active_provider: Some("opencode-go".into()),
            active_model: Some("typed-outside-the-catalog".into()),
            ..Settings::default()
        };
        settings.apply_to(&mut config).unwrap();
        assert!(
            config.base_url.starts_with("https://"),
            "{}",
            config.base_url
        );
        assert_eq!(config.model, "typed-outside-the-catalog");
    }

    #[test]
    fn blank_model_falls_back_to_the_catalog_default() {
        let dir = temp_dir();
        let mut config = base_config(&dir);
        let settings = Settings {
            providers: vec![Provider {
                id: "opencode-go".into(),
                display_name: "opencode-go".into(),
                base_url: String::new(),
                api_key: Some("sk-test".into()),
                models: vec![],
                source: "catalog".into(),
                ..Provider::default()
            }],
            active_provider: Some("opencode-go".into()),
            active_model: None,
            ..Settings::default()
        };
        settings.apply_to(&mut config).unwrap();
        assert!(config.base_url.starts_with("https://"));
        assert!(!config.model.is_empty());
    }

    #[test]
    fn provider_api_key_paste_artifacts_are_stripped() {
        assert_eq!(
            sanitize_api_key("\u{feff}\"sk-abc\n\"").as_deref(),
            Some("sk-abc")
        );
        assert_eq!(sanitize_api_key("  sk-abc  ").as_deref(), Some("sk-abc"));
        assert_eq!(sanitize_api_key(" \n\t "), None);

        let dir = temp_dir();
        let mut config = base_config(&dir);
        let settings = Settings {
            providers: vec![Provider {
                id: "saved".into(),
                display_name: "Saved".into(),
                base_url: "https://saved.example".into(),
                api_key: Some("\u{feff}\"sk-abc\n\"".into()),
                models: vec![],
                source: "catalog".into(),
                ..Provider::default()
            }],
            active_provider: Some("saved".into()),
            active_model: Some("saved-model".into()),
            ..Settings::default()
        };
        settings.apply_to(&mut config).unwrap();
        assert_eq!(config.api_key.as_deref(), Some("sk-abc"));
    }

    #[test]
    fn blank_patch_keeps_the_existing_api_key() {
        let mut settings = Settings {
            api_key: Some("old-key".into()),
            ..Settings::default()
        };
        settings.merge(Settings {
            api_key: Some("  ".into()),
            ..Settings::default()
        });
        assert_eq!(settings.api_key.as_deref(), Some("old-key"));
        settings.merge(Settings {
            api_key: Some("new-key".into()),
            ..Settings::default()
        });
        assert_eq!(settings.api_key.as_deref(), Some("new-key"));
    }

    #[test]
    fn web_search_settings_merge_clears_and_hides_the_key() {
        let mut settings = Settings::default();
        settings.merge(Settings {
            web_search_provider: Some("bocha".into()),
            web_search_mode: Some("quality".into()),
            web_search_api_key: Some("  sk-search \n".into()),
            ..Settings::default()
        });
        assert_eq!(settings.web_search_provider_name(), "bocha");
        assert_eq!(settings.web_search_mode_name(), "quality");
        assert_eq!(settings.web_search_api_key.as_deref(), Some("sk-search"));
        assert!(settings.web_search_has_key());

        // Blank key keeps it, an explicit clear removes it.
        settings.merge(Settings {
            web_search_api_key: Some("   ".into()),
            ..Settings::default()
        });
        assert_eq!(settings.web_search_api_key.as_deref(), Some("sk-search"));
        settings.merge(Settings {
            web_search_clear_key: true,
            ..Settings::default()
        });
        assert!(!settings.web_search_has_key());

        // Switching off also erases the key so a later enable starts clean.
        settings.merge(Settings {
            web_search_api_key: Some("sk-again".into()),
            ..Settings::default()
        });
        settings.merge(Settings {
            web_search_provider: Some("off".into()),
            ..Settings::default()
        });
        assert_eq!(settings.web_search_provider_name(), "off");
        assert!(!settings.web_search_has_key());

        // The view JSON carries a boolean, never the key.
        let view = json!({
            "provider": settings.web_search_provider_name(),
            "mode": settings.web_search_mode_name(),
            "hasKey": settings.web_search_has_key(),
        });
        assert!(view.get("key").is_none());
    }

    #[test]
    fn route_profile_applies_stored_windows_before_the_slider() {
        let settings = Settings {
            providers: vec![Provider {
                id: "local".into(),
                display_name: "Local".into(),
                base_url: "http://127.0.0.1:8080/v1".into(),
                api_key: Some("sk".into()),
                models: vec![ProviderModel {
                    id: "typed".into(),
                    name: "Typed".into(),
                    reasoning_efforts: None,
                    context_window: Some(262_144),
                    detected_context_window: Some(131_072),
                }],
                ..Provider::default()
            }],
            context_size_k: Some(256),
            worker_context_size_k: Some(64),
            ..Settings::default()
        };
        let (_, profile) = settings.route_profile("local", "typed").expect("route");
        assert_eq!(profile.context_window, Some(256_000));
        let (_, worker) = settings
            .worker_route_profile("local", "typed")
            .expect("worker");
        assert_eq!(worker.context_window, Some(64_000));

        // A known catalog model falls back to its catalog row when the stored
        // row has no window.
        let catalog = Settings {
            providers: vec![Provider {
                id: "amazon-bedrock".into(),
                display_name: "Bedrock".into(),
                base_url: "https://bedrock.example".into(),
                api_key: Some("sk".into()),
                ..Provider::default()
            }],
            ..Settings::default()
        };
        let (_, profile) = catalog
            .route_profile("amazon-bedrock", "amazon.nova-micro-v1:0")
            .expect("route");
        assert_eq!(profile.context_window, Some(128_000));

        // No catalog row and no stored window: the 262,144 default, capped by
        // the 262K slider default.
        let typed = Settings {
            providers: vec![Provider {
                id: "local".into(),
                display_name: "Local".into(),
                base_url: "http://127.0.0.1:8080/v1".into(),
                api_key: Some("sk".into()),
                ..Provider::default()
            }],
            ..Settings::default()
        };
        let (_, profile) = typed.route_profile("local", "typed").expect("route");
        assert_eq!(profile.context_window, Some(262_000));
    }

    #[test]
    fn apply_to_carries_the_active_models_windows() {
        let dir = temp_dir();
        let settings = Settings {
            providers: vec![Provider {
                id: "local".into(),
                display_name: "Local".into(),
                base_url: "http://127.0.0.1:8080/v1".into(),
                api_key: Some("sk".into()),
                models: vec![ProviderModel {
                    id: "typed".into(),
                    name: "Typed".into(),
                    reasoning_efforts: None,
                    context_window: Some(262_144),
                    detected_context_window: Some(131_072),
                }],
                ..Provider::default()
            }],
            active_provider: Some("local".into()),
            active_model: Some("typed".into()),
            ..Settings::default()
        };
        let mut config = base_config(&dir);
        settings.apply_to(&mut config).unwrap();
        assert_eq!(config.context_window, Some(262_144));
        assert_eq!(config.detected_context_window, Some(131_072));
    }

    #[test]
    fn route_profile_rebuilds_a_saved_provider() {
        let settings = Settings {
            providers: vec![Provider {
                id: "deepseek".into(),
                display_name: "DeepSeek".into(),
                base_url: "https://api.deepseek.example".into(),
                api_key: Some(" \"sk-key\" ".into()),
                ..Provider::default()
            }],
            ..Settings::default()
        };
        let (route, profile) = settings
            .route_profile("deepseek", "deepseek-flash")
            .expect("resolvable route");
        assert_eq!(route.id, "deepseek");
        assert_eq!(route.api, "openai-completions");
        assert_eq!(route.base_url, "https://api.deepseek.example");
        assert_eq!(route.api_key, "sk-key");
        assert_eq!(profile.id, "deepseek-flash");
        assert!(profile.context_window.unwrap() > 0);
        assert!(profile.max_tokens.unwrap() > 0);
    }

    #[test]
    fn route_profile_refuses_a_deleted_provider_or_missing_endpoint() {
        let saved = Settings {
            providers: vec![Provider {
                id: "saved".into(),
                display_name: "Saved".into(),
                base_url: "https://saved.example".into(),
                api_key: Some("sk".into()),
                ..Provider::default()
            }],
            ..Settings::default()
        };
        assert!(saved.route_profile("deleted", "m").is_none());

        let keyless = Settings {
            providers: vec![Provider {
                id: "keyless".into(),
                base_url: "https://keyless.example".into(),
                ..Provider::default()
            }],
            ..Settings::default()
        };
        let (route, _) = keyless
            .route_profile("keyless", "m")
            .expect("an empty API key is allowed");
        assert_eq!(route.api_key, "");
        let view = keyless.providers[0].view();
        assert!(!view.has_api_key);
        assert!(view.ready, "a resolvable URL is enough to call");

        let endpointless = Settings {
            providers: vec![Provider {
                id: "endpointless".into(),
                api_key: Some("sk".into()),
                ..Provider::default()
            }],
            ..Settings::default()
        };
        assert!(endpointless.route_profile("endpointless", "m").is_none());
    }

    #[test]
    fn saved_web_search_settings_round_trip_without_viewing_the_key() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        let settings = Settings {
            web_search_provider: Some("deepseek".into()),
            web_search_mode: Some("speed".into()),
            web_search_api_key: Some("sk-secret".into()),
            ..Settings::default()
        };
        Settings::save(&db, &settings).unwrap();
        let loaded = Settings::load(&db).unwrap();
        assert_eq!(loaded.web_search_provider_name(), "deepseek");
        assert_eq!(loaded.web_search_mode_name(), "speed");
        assert_eq!(loaded.web_search_api_key.as_deref(), Some("sk-secret"));

        let mut config = base_config(&dir);
        loaded.apply_to(&mut config).unwrap();
        assert_eq!(config.web_search_provider, "deepseek");
        assert_eq!(config.web_search_mode, "speed");
        assert_eq!(config.web_search_api_key.as_deref(), Some("sk-secret"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn browser_persist_login_defaults_on_and_round_trips() {
        let mut settings = Settings::default();
        assert!(settings.browser_persist_login());
        settings.merge(Settings {
            browser_persist_login: Some(false),
            ..Settings::default()
        });
        assert!(!settings.browser_persist_login());

        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        Settings::save(&db, &settings).unwrap();
        let loaded = Settings::load(&db).unwrap();
        assert_eq!(loaded.browser_persist_login, Some(false));
        assert!(!loaded.browser_persist_login());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn auto_approve_policies_and_always_allow_lists_merge_and_round_trip() {
        let mut settings = Settings::default();
        assert_eq!(settings.browser_auto_approve_name(), "always");
        assert_eq!(settings.cua_auto_approve_name(), "ask");
        // Preview/animation default on for old configs, but only effective when
        // the desktop main switch is enabled.
        assert!(!settings.cua_show_preview());
        assert!(!settings.cua_show_animations());
        settings.cua_enabled = Some(true);
        assert!(settings.cua_show_preview());
        assert!(settings.cua_show_animations());

        settings.merge(Settings {
            browser_auto_approve: Some("ask".into()),
            cua_auto_approve: Some("always".into()),
            cua_show_preview: Some(false),
            cua_show_animations: Some(false),
            browser_always_allow_origins: vec![
                "https://example.com".into(),
                " https://example.com ".into(),
                "https://docs.example.org".into(),
                "".into(),
            ],
            cua_always_allow_apps: vec![
                "C:\\Windows\\notepad.exe".into(),
                "C:\\Windows\\notepad.exe".into(),
            ],
            ..Settings::default()
        });
        assert_eq!(settings.browser_auto_approve_name(), "ask");
        assert_eq!(settings.cua_auto_approve_name(), "always");
        assert!(!settings.cua_show_preview());
        assert!(!settings.cua_show_animations());
        assert_eq!(
            settings.browser_always_allow_origins,
            vec![
                "https://example.com".to_string(),
                "https://docs.example.org".to_string()
            ]
        );
        assert_eq!(
            settings.cua_always_allow_apps,
            vec!["C:\\Windows\\notepad.exe".to_string()]
        );

        // Unknown policy values are ignored and unrelated patches keep lists.
        settings.merge(Settings {
            cua_auto_approve: Some("bogus".into()),
            theme: Some("dark".into()),
            ..Settings::default()
        });
        assert_eq!(settings.cua_auto_approve_name(), "always");
        assert_eq!(settings.browser_always_allow_origins.len(), 2);
        assert_eq!(settings.cua_always_allow_apps.len(), 1);

        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        Settings::save(&db, &settings).unwrap();
        let loaded = Settings::load(&db).unwrap();
        assert_eq!(loaded.browser_auto_approve_name(), "ask");
        assert_eq!(loaded.cua_auto_approve_name(), "always");
        assert_eq!(loaded.cua_show_preview, Some(false));
        assert_eq!(loaded.cua_show_animations, Some(false));
        assert!(!loaded.cua_show_preview());
        assert!(!loaded.cua_show_animations());
        assert_eq!(loaded.browser_always_allow_origins.len(), 2);
        assert_eq!(
            loaded.cua_always_allow_apps,
            vec!["C:\\Windows\\notepad.exe".to_string()]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn app_split_ratio_defaults_clamps_and_round_trips() {
        let mut settings = Settings::default();
        assert_eq!(settings.app_split_ratio_value(), 0.5);
        settings.merge(Settings {
            app_split_ratio: Some(0.62),
            ..Settings::default()
        });
        assert_eq!(settings.app_split_ratio_value(), 0.62);
        settings.merge(Settings {
            app_split_ratio: Some(0.99),
            ..Settings::default()
        });
        assert_eq!(settings.app_split_ratio_value(), 0.75);
        settings.merge(Settings {
            app_split_ratio: Some(0.01),
            ..Settings::default()
        });
        assert_eq!(settings.app_split_ratio_value(), 0.25);
        // A non-finite patch is ignored instead of poisoning the ratio.
        settings.merge(Settings {
            app_split_ratio: Some(f64::NAN),
            ..Settings::default()
        });
        assert_eq!(settings.app_split_ratio_value(), 0.25);
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        Settings::save(&db, &settings).unwrap();
        let loaded = Settings::load(&db).unwrap();
        assert_eq!(loaded.app_split_ratio_value(), 0.25);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
