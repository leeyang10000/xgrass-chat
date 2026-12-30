//! Generated provider/model directory shared with the UI.
//!
//! `provider_catalog.json` is produced by `ui/scripts/sync-provider-catalog.mjs`
//! from deepseek-harness `PROVIDER_DATA` and the installed pi-ai catalog. The
//! provider layer carries `env` / `baseURLEnv` / `defaultBaseURL`; every chat
//! model carries its own `baseUrl` and wire `api`, which is what lets routes
//! such as opencode-go send to a model-specific endpoint even though harness
//! ships no provider-level URL for them.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

/// One provider row from the generated snapshot.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogProvider {
    pub id: String,
    pub display_name: String,
    /// Harness `defaultBaseURL`; empty for routes that only resolve per model.
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub env: Vec<String>,
    #[serde(default)]
    pub base_url_env: Vec<String>,
    #[serde(default)]
    pub models: HashMap<String, CatalogModel>,
}

/// One selectable reasoning level from the generated snapshot.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogReasoningEffort {
    /// Picker id (`off|minimal|low|medium|high|xhigh|max`).
    pub id: String,
    /// Display label.
    pub name: String,
    /// Protocol spelling; absent means the id itself, and a `null` map entry
    /// declares the protocol's own off state (no value sent).
    #[serde(default)]
    pub wire: Option<String>,
}

/// One model's selectable reasoning levels.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogReasoning {
    pub efforts: Vec<CatalogReasoningEffort>,
    /// The level a request naming none runs at; `off` when the model has it.
    #[serde(default)]
    pub default_effort: Option<String>,
}

/// One chat model from the generated snapshot.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogModel {
    pub id: String,
    pub name: String,
    /// The model's own endpoint; empty for routes configured entirely by env.
    #[serde(default)]
    pub base_url: String,
    /// Wire protocol, such as `openai-completions` or `anthropic-messages`.
    pub api: String,
    /// Adapter-owned maximum combined request + response context.
    #[serde(default)]
    pub context_window: Option<u64>,
    /// Adapter-owned maximum output tokens.
    #[serde(default)]
    pub max_tokens: Option<u64>,
    /// Absent means the model offers no reasoning effort.
    #[serde(default)]
    pub reasoning: Option<CatalogReasoning>,
}

#[derive(Debug, Deserialize)]
struct CatalogFile {
    providers: HashMap<String, CatalogProvider>,
}

static CATALOG: OnceLock<HashMap<String, CatalogProvider>> = OnceLock::new();

fn catalog() -> &'static HashMap<String, CatalogProvider> {
    CATALOG.get_or_init(|| {
        serde_json::from_str::<CatalogFile>(include_str!("provider_catalog.json"))
            .expect("generated provider catalog is valid JSON")
            .providers
    })
}

/// One provider row by route id.
pub fn provider(id: &str) -> Option<&'static CatalogProvider> {
    catalog().get(id.trim())
}

/// One model by provider and model id.
pub fn model(provider_id: &str, model_id: &str) -> Option<&'static CatalogModel> {
    provider(provider_id)?.models.get(model_id.trim())
}

/// The provider-level `defaultBaseURL`, when the catalog ships one.
pub fn provider_base_url(id: &str) -> Option<&'static str> {
    provider(id)
        .map(|entry| entry.base_url.trim())
        .filter(|url| !url.is_empty())
}

/// The model-level `baseUrl`, when the catalog ships one.
pub fn model_base_url(provider_id: &str, model_id: &str) -> Option<&'static str> {
    model(provider_id, model_id)
        .map(|entry| entry.base_url.trim())
        .filter(|url| !url.is_empty())
}

/// The model's wire protocol from the catalog.
pub fn model_api(provider_id: &str, model_id: &str) -> Option<&'static str> {
    model(provider_id, model_id).map(|entry| entry.api.as_str())
}

/// The model's maximum context window, when the catalog knows it.
pub fn model_context_window(provider_id: &str, model_id: &str) -> Option<u64> {
    model(provider_id, model_id).and_then(|entry| entry.context_window)
}

/// The model's maximum output tokens, when the catalog knows it.
pub fn model_max_tokens(provider_id: &str, model_id: &str) -> Option<u64> {
    model(provider_id, model_id).and_then(|entry| entry.max_tokens)
}

/// Output cap for a chat request: catalog `maxTokens` when present, otherwise
/// a window-based default, never larger than the context window.
///
/// Unlisted models: ~262K context → [`DEFAULT_MAX_TOKENS`] (131,072); ~1M
/// context → [`DEFAULT_MAX_TOKENS_1M`] (256K).
pub fn effective_max_tokens(provider_id: &str, model_id: &str, window: u64) -> u64 {
    model_max_tokens(provider_id, model_id)
        .unwrap_or_else(|| unlisted_max_tokens(window))
        .min(window)
        .max(1)
}

fn unlisted_max_tokens(window: u64) -> u64 {
    if window >= 1_000_000 {
        DEFAULT_MAX_TOKENS_1M
    } else {
        DEFAULT_MAX_TOKENS
    }
}

/// The model window assumed when neither the user nor any probe knows one.
/// Aligns with the common Strata / Qwen engine window instead of the old 128K.
pub const DEFAULT_CONTEXT_WINDOW: u64 = 262_144;
/// Output cap for unlisted models whose context is below 1M (262K-class).
pub const DEFAULT_MAX_TOKENS: u64 = 131_072;
/// Output cap for unlisted models whose context is 1M or larger (256K).
pub const DEFAULT_MAX_TOKENS_1M: u64 = 262_144;
/// The global slider's default, in K tokens. 262K keeps the 262,144 default
/// visible without requiring a user edit.
pub const DEFAULT_CONTEXT_SIZE_K: u32 = 262;

/// The context window the shell should actually use for a route.
///
/// Priority: the user's per-model value, then the last probe result, then the
/// catalog row, then [`DEFAULT_CONTEXT_WINDOW`]. The global slider always caps
/// the result, so the occupancy denominator is `min(model window, slider)`.
pub fn effective_context_window(
    configured: Option<u64>,
    detected: Option<u64>,
    provider_id: &str,
    model_id: &str,
    context_size_k: u32,
) -> u64 {
    let model_window = configured
        .filter(|window| *window > 0)
        .or_else(|| detected.filter(|window| *window > 0))
        .or_else(|| model_context_window(provider_id, model_id))
        .filter(|window| *window > 0)
        .unwrap_or(DEFAULT_CONTEXT_WINDOW);
    let slider = (context_size_k as u64).saturating_mul(1_000).max(1);
    model_window.min(slider).max(1)
}

/// The model a freshly added catalog route should send.
///
/// The snapshot interleaves protocols, so the first HashMap value would often
/// be a model this shell cannot send. Prefer Completions, then any chat row,
/// both in id order so the choice matches the generated TypeScript catalog.
pub fn default_model(provider_id: &str) -> Option<&'static CatalogModel> {
    let entry = provider(provider_id)?;
    entry
        .models
        .values()
        .filter(|model| model.api == "openai-completions")
        .min_by_key(|model| model.id.as_str())
        .or_else(|| entry.models.values().min_by_key(|model| model.id.as_str()))
}

/// The endpoint this route should call without a user-typed URL.
///
/// Prefer the named model's catalog `baseUrl`, then the provider default,
/// then the catalog default model's URL so routes such as opencode-go still
/// resolve when the picker names a model the snapshot does not list.
pub fn resolved_base_url(provider_id: &str, model_id: &str) -> Option<&'static str> {
    model_base_url(provider_id, model_id)
        .or_else(|| provider_base_url(provider_id))
        .or_else(|| {
            let model = default_model(provider_id)?;
            let url = model.base_url.trim();
            (!url.is_empty()).then_some(url)
        })
}

/// The endpoint "Fetch available models" interrogates when the form has no
/// typed URL. Only `opencode-go` does this: it has no provider-level URL, and
/// the live listing is what the user's key can actually call. Other catalog
/// routes keep the installed snapshot (matching harness).
pub fn listing_base_url(provider_id: &str) -> Option<&'static str> {
    if provider_id.trim() != "opencode-go" {
        return None;
    }
    resolved_base_url(provider_id, "")
}

/// Whether the catalog can produce an absolute endpoint for this route
/// without a user-typed URL.
///
/// A provider-level default is enough. Otherwise at least one of the models
/// the route will serve must carry its own endpoint; an empty `model_ids`
/// asks about the whole built-in catalog. Named ids that the snapshot does
/// not list still resolve when the provider itself has a catalog endpoint.
pub fn can_resolve_url(provider_id: &str, model_ids: &[String]) -> bool {
    let Some(entry) = provider(provider_id) else {
        return false;
    };
    if !entry.base_url.trim().is_empty() {
        return true;
    }
    if model_ids.is_empty() {
        return entry
            .models
            .values()
            .any(|model| !model.base_url.trim().is_empty());
    }
    model_ids
        .iter()
        .any(|model_id| resolved_base_url(provider_id, model_id).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opencode_go_lists_from_its_completions_endpoint() {
        let url = listing_base_url("opencode-go").expect("opencode-go listing");
        assert_eq!(url, "https://opencode.ai/inference/go/openai/v1");
        assert!(url.ends_with("/openai/v1"), "{url}");
        assert_eq!(listing_base_url("openai"), None);
        assert_eq!(listing_base_url("opencode"), None);
        assert_eq!(listing_base_url(""), None);
    }

    #[test]
    fn opencode_go_flash_has_a_model_endpoint() {
        assert_eq!(
            model_base_url("opencode-go", "deepseek-v4.1-flash"),
            Some("https://opencode.ai/inference/go/openai/v1")
        );
        assert_eq!(
            model_api("opencode-go", "deepseek-v4.1-flash"),
            Some("openai-completions")
        );
        assert!(can_resolve_url(
            "opencode-go",
            &["deepseek-v4.1-flash".into()]
        ));
        let fallback = resolved_base_url("opencode-go", "typed-outside-the-catalog")
            .expect("catalog default endpoint");
        assert!(fallback.starts_with("https://"), "{fallback}");
        assert!(can_resolve_url(
            "opencode-go",
            &["typed-outside-the-catalog".into()]
        ));
    }

    #[test]
    fn deepseek_ships_a_provider_default() {
        assert_eq!(
            provider_base_url("deepseek"),
            Some("https://api.deepseek.com")
        );
        assert!(can_resolve_url("deepseek", &[]));
        assert!(can_resolve_url(
            "deepseek",
            &["typed-outside-the-catalog".into()]
        ));
    }

    #[test]
    fn default_model_prefers_completions() {
        let model = default_model("opencode-go").expect("catalog");
        assert_eq!(model.api, "openai-completions");
        assert!(!model.base_url.trim().is_empty());
    }

    #[test]
    fn effective_window_prefers_configured_then_detected_then_catalog() {
        assert_eq!(
            effective_context_window(Some(32_768), Some(100_000), "custom", "m", 1024),
            32_768
        );
        assert_eq!(
            effective_context_window(None, Some(100_000), "custom", "m", 1024),
            100_000
        );
        assert_eq!(
            effective_context_window(None, None, "amazon-bedrock", "amazon.nova-micro-v1:0", 1024),
            128_000
        );
        // Unknown model: 262,144 default, capped by the slider.
        assert_eq!(
            effective_context_window(None, None, "custom", "m", 262),
            262_000
        );
        assert_eq!(
            effective_context_window(None, None, "custom", "m", 1024),
            262_144
        );
        assert_eq!(
            effective_context_window(Some(262_144), None, "custom", "m", 256),
            256_000
        );
        assert_eq!(
            effective_context_window(Some(262_144), None, "custom", "m", 1024),
            262_144
        );
    }

    #[test]
    fn unlisted_max_tokens_follow_the_context_window() {
        assert_eq!(effective_max_tokens("custom", "m", 64_000), 64_000);
        assert_eq!(
            effective_max_tokens("custom", "m", 262_144),
            DEFAULT_MAX_TOKENS
        );
        assert_eq!(
            effective_max_tokens("custom", "m", 1_000_000),
            DEFAULT_MAX_TOKENS_1M
        );
        assert_eq!(
            effective_max_tokens("deepseek", "deepseek-flash", 64_000),
            64_000
        );
        let flash = model("deepseek", "deepseek-flash").expect("catalog");
        if let Some(listed) = flash.max_tokens {
            assert_eq!(
                effective_max_tokens("deepseek", "deepseek-flash", listed + 1_000),
                listed
            );
        }
    }

    #[test]
    fn catalog_models_carry_optional_capacity() {
        let model: CatalogModel = serde_json::from_value(serde_json::json!({
            "id": "m",
            "name": "M",
            "baseUrl": "https://example/v1",
            "api": "openai-completions",
            "contextWindow": 200000,
            "maxTokens": 16000,
        }))
        .unwrap();
        assert_eq!(model.context_window, Some(200_000));
        assert_eq!(model.max_tokens, Some(16_000));

        // Older generated snapshots omit both fields.
        let model: CatalogModel = serde_json::from_value(serde_json::json!({
            "id": "m",
            "name": "M",
            "baseUrl": "",
            "api": "openai-completions",
        }))
        .unwrap();
        assert!(model.context_window.is_none());
        assert!(model.max_tokens.is_none());
    }

    #[test]
    fn generated_models_include_pi_ai_capacity() {
        let nova = model("amazon-bedrock", "amazon.nova-micro-v1:0").expect("catalog");
        assert_eq!(nova.context_window, Some(128_000));
        assert_eq!(nova.max_tokens, Some(10_000));
        let flash = model("deepseek", "deepseek-flash").expect("catalog");
        assert!(flash.context_window.unwrap_or(0) >= 128_000);
    }

    #[test]
    fn azure_cannot_resolve_without_env_or_url() {
        assert!(!can_resolve_url("azure", &[]));
    }

    #[test]
    fn catalog_carries_reasoning_efforts() {
        let entry = model("anthropic", "claude-fable-5").expect("catalog");
        let reasoning = entry.reasoning.as_ref().expect("reasoning");
        assert!(reasoning.efforts.iter().any(|effort| effort.id == "xhigh"));
        assert!(reasoning.efforts.iter().any(|effort| effort.id == "max"));
        assert!(reasoning.efforts.iter().all(|effort| effort.id != "off"));
        assert!(reasoning.default_effort.is_none());

        let entry = model("amazon-bedrock", "amazon.nova-lite-v1:0").expect("catalog");
        assert!(entry.reasoning.is_none());
    }
}
