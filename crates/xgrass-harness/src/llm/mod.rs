//! LLM runtime: adapter registry plus the provider-neutral stream contract.

pub mod anthropic;
pub mod bedrock;
pub mod estimate;
pub mod google;
pub mod mistral;
pub mod openai_completions;
pub mod pi_messages;
pub mod responses;
pub(crate) mod sse;
pub mod types;

use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::Arc;

use async_trait::async_trait;
use futures::Stream;

pub use types::*;

/// A boxed adapter chunk stream.
pub type LlmStream = Pin<Box<dyn Stream<Item = Result<StreamChunk, LlmError>> + Send>>;

/// One configured provider route the runtime can dispatch to.
#[derive(Clone, Debug, Default)]
pub struct ProviderRoute {
    /// Route key (the app's provider id).
    pub id: String,
    /// Wire protocol key from the provider catalog, e.g. `openai-completions`.
    pub api: String,
    /// Base URL without a trailing slash.
    pub base_url: String,
    /// Bearer credential, when configured.
    pub api_key: String,
    /// Additional transport headers owned by the caller.
    pub headers: Vec<(String, String)>,
    /// `normal` / `always`; absent keeps the default (transient errors only).
    pub retry_mode: Option<String>,
}

/// Capability facts for one exact provider/model route.
#[derive(Clone, Debug, Default)]
pub struct ModelProfile {
    /// Model id passed to the provider.
    pub id: String,
    /// Maximum combined request and response context.
    pub context_window: Option<u64>,
    /// Maximum output tokens.
    pub max_tokens: Option<u64>,
    /// Whether the model accepts image input.
    pub supports_images: bool,
    /// Whether the model accepts a reasoning effort.
    pub supports_reasoning: bool,
}

/// One adapter translating a neutral request into a provider stream.
#[async_trait]
pub trait LlmAdapter: Send + Sync {
    /// Wire-protocol key this adapter serves (`openai-completions`, …).
    fn api(&self) -> &'static str;

    /// Stream one request. The returned stream may yield errors, but it must
    /// end with a `finish` chunk; adapters never throw after the stream starts.
    async fn stream(
        &self,
        route: &ProviderRoute,
        profile: &ModelProfile,
        options: GenerateOptions,
    ) -> Result<LlmStream, LlmError>;
}

/// The adapter registry. Unknown `api` values fail loudly with the supported
/// list, never falling back to chat completions.
pub struct LlmRuntime {
    adapters: BTreeMap<String, Arc<dyn LlmAdapter>>,
}

impl Default for LlmRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl LlmRuntime {
    /// An empty registry (tests build minimal ones).
    pub fn new() -> Self {
        Self {
            adapters: BTreeMap::new(),
        }
    }

    /// The production registry with every implemented adapter.
    pub fn with_builtin_adapters() -> Self {
        let mut runtime = Self::new();
        runtime.register(Arc::new(
            openai_completions::OpenAiCompletionsAdapter::default(),
        ));
        runtime.register(Arc::new(anthropic::AnthropicMessagesAdapter));
        runtime.register(Arc::new(responses::ResponsesAdapter::new(
            responses::ResponsesKind::OpenAi,
        )));
        runtime.register(Arc::new(responses::ResponsesAdapter::new(
            responses::ResponsesKind::Azure,
        )));
        runtime.register(Arc::new(responses::ResponsesAdapter::new(
            responses::ResponsesKind::Codex,
        )));
        runtime.register(Arc::new(google::GoogleAdapter::new(
            google::GoogleKind::GenerativeAi,
        )));
        runtime.register(Arc::new(google::GoogleAdapter::new(
            google::GoogleKind::Vertex,
        )));
        runtime.register(Arc::new(bedrock::BedrockConverseAdapter));
        runtime.register(Arc::new(mistral::MistralConversationsAdapter));
        runtime.register(Arc::new(pi_messages::PiMessagesAdapter));
        runtime
    }

    /// Register one adapter under its `api` key.
    pub fn register(&mut self, adapter: Arc<dyn LlmAdapter>) {
        self.adapters.insert(adapter.api().to_string(), adapter);
    }

    /// Registered api keys, sorted.
    pub fn supported_apis(&self) -> Vec<&str> {
        self.adapters.keys().map(String::as_str).collect()
    }

    /// Dispatch one request to the adapter serving `route.api`.
    pub async fn stream(
        &self,
        route: &ProviderRoute,
        profile: &ModelProfile,
        options: GenerateOptions,
    ) -> Result<LlmStream, LlmError> {
        let Some(adapter) = self.adapters.get(&route.api) else {
            return Err(LlmError::code(
                codes::UNSUPPORTED_API,
                format!(
                    "provider \"{}\" uses unsupported api \"{}\"; supported apis: {}",
                    route.id,
                    route.api,
                    self.supported_apis().join(", ")
                ),
            ));
        };
        validate_route(route)?;
        adapter.stream(route, profile, options).await
    }
}

/// Validate a route before any network call: the base URL must parse, be
/// http(s), and carry a host; the API key must be header-safe.
pub fn validate_route(route: &ProviderRoute) -> Result<(), LlmError> {
    let url = reqwest::Url::parse(&route.base_url).map_err(|error| {
        LlmError::code(
            codes::INVALID_REQUEST,
            format!(
                "provider \"{}\" base url \"{}\" is not a valid URL: {error}",
                route.id, route.base_url
            ),
        )
    })?;
    match url.scheme() {
        "http" | "https" => {}
        scheme => {
            return Err(LlmError::code(
                codes::INVALID_REQUEST,
                format!(
                    "provider \"{}\" base url scheme \"{scheme}\" must be http or https",
                    route.id
                ),
            ))
        }
    }
    if url.host_str().is_none() {
        return Err(LlmError::code(
            codes::INVALID_REQUEST,
            format!("provider \"{}\" base url has no host", route.id),
        ));
    }
    if !route.api_key.is_empty() {
        let key = sanitize_api_key(&route.api_key);
        reqwest::header::HeaderValue::from_str(&format!("Bearer {key}")).map_err(|_| {
            LlmError::code(
                codes::INVALID_REQUEST,
                format!("provider \"{}\" api key is not header-safe", route.id),
            )
        })?;
    }
    Ok(())
}

/// Strip characters that cannot travel in an HTTP header, matching the app's
/// existing requests: newlines, quotes, a BOM and surrounding whitespace.
pub fn sanitize_api_key(key: &str) -> String {
    key.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        .replace(['\r', '\n', '"'], "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_keys_are_sanitized() {
        assert_eq!(sanitize_api_key("  \"sk-1\"\n"), "sk-1");
    }

    #[test]
    fn invalid_routes_are_rejected_before_dispatch() {
        let route = ProviderRoute {
            id: "test".into(),
            api: "openai-completions".into(),
            base_url: "not a url".into(),
            ..Default::default()
        };
        assert_eq!(
            validate_route(&route).unwrap_err().code_str(),
            codes::INVALID_REQUEST
        );
        let route = ProviderRoute {
            base_url: "ftp://example.com".into(),
            ..route
        };
        assert_eq!(
            validate_route(&route).unwrap_err().code_str(),
            codes::INVALID_REQUEST
        );
    }

    #[test]
    fn unknown_api_lists_the_supported_set() {
        let runtime = LlmRuntime::with_builtin_adapters();
        assert_eq!(
            runtime.supported_apis(),
            vec![
                "anthropic-messages",
                "azure-openai-responses",
                "bedrock-converse-stream",
                "google-generative-ai",
                "google-vertex",
                "mistral-conversations",
                "openai-codex-responses",
                "openai-completions",
                "openai-responses",
                "pi-messages",
            ]
        );
    }
}
