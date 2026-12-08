//! `mistral-conversations` adapter: Mistral's OpenAI-compatible chat stream.

use async_trait::async_trait;

use crate::llm::openai_completions::{build_body, request_chat_stream};
use crate::llm::{
    codes, GenerateOptions, LlmAdapter, LlmError, LlmStream, ModelProfile, ProviderRoute,
};

/// Adapter for Mistral's Conversations API.
#[derive(Default)]
pub struct MistralConversationsAdapter;

#[async_trait]
impl LlmAdapter for MistralConversationsAdapter {
    fn api(&self) -> &'static str {
        "mistral-conversations"
    }

    async fn stream(
        &self,
        route: &ProviderRoute,
        profile: &ModelProfile,
        options: GenerateOptions,
    ) -> Result<LlmStream, LlmError> {
        let base = reqwest::Url::parse(route.base_url.trim_end_matches('/')).map_err(|error| {
            LlmError::code(
                codes::INVALID_REQUEST,
                format!("provider \"{}\" base url is invalid: {error}", route.id),
            )
        })?;
        let mut origin = base.origin().ascii_serialization();
        origin.push_str("/v1/chat/completions");
        let mut body = build_body(&options, profile);
        if let Some(object) = body.as_object_mut() {
            // Mistral does not document the OpenAI usage option.
            object.remove("stream_options");
        }
        let affinity = options.session_id.clone().unwrap_or_default();
        let headers: Vec<(&str, &str)> = if affinity.is_empty() {
            Vec::new()
        } else {
            vec![("x-affinity", affinity.as_str())]
        };
        request_chat_stream(route, profile, options, &origin, &headers, Some(body)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_api_key_is_the_advertised_protocol() {
        assert_eq!(MistralConversationsAdapter.api(), "mistral-conversations");
    }
}
