//! Factory for constructing [`LlmProvider`] instances from [`LlmConfig`].

use std::sync::Arc;

use crate::anthropic::AnthropicProvider;
use crate::config::LlmConfig;
use crate::faux::FauxProvider;
use crate::openai::OpenAiProvider;
use crate::provider::LlmProvider;

/// Build an [`LlmProvider`] instance from configuration.
///
/// Supported provider names:
/// - `"faux"` -> [`FauxProvider`] (offline testing)
/// - `"anthropic"` -> [`AnthropicProvider`]
/// - `"openai"`, `"openrouter"`, `"gemini"`, `"ollama"`, `"openai-compatible"` -> [`OpenAiProvider`]
pub fn build_provider(config: &LlmConfig) -> anyhow::Result<Arc<dyn LlmProvider>> {
    match config.provider.to_lowercase().as_str() {
        "faux" => Ok(Arc::new(FauxProvider::new())),
        "anthropic" => Ok(Arc::new(AnthropicProvider::new(config.clone())?)),
        "openai" | "openrouter" | "gemini" | "ollama" | "openai-compatible" => {
            Ok(Arc::new(OpenAiProvider::new(config.clone())?))
        }
        other => anyhow::bail!(
            "Unknown LLM provider '{}'. Supported: openai, openrouter, gemini, ollama, openai-compatible, anthropic, faux",
            other
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::LlmRole;

    #[test]
    fn test_build_providers() {
        let faux_cfg = LlmConfig {
            provider: "faux".to_string(),
            api_key: None,
            base_url: None,
            model: "faux".to_string(),
            max_tokens: 100,
            temperature: 0.0,
            role: LlmRole::Scoring,
        };
        assert_eq!(build_provider(&faux_cfg).unwrap().name(), "faux");

        let anthropic_cfg = LlmConfig {
            provider: "anthropic".to_string(),
            ..faux_cfg.clone()
        };
        assert_eq!(build_provider(&anthropic_cfg).unwrap().name(), "anthropic");

        let openrouter_cfg = LlmConfig {
            provider: "openrouter".to_string(),
            ..faux_cfg.clone()
        };
        assert_eq!(build_provider(&openrouter_cfg).unwrap().name(), "openrouter");

        let unknown_cfg = LlmConfig {
            provider: "invalid-provider".to_string(),
            ..faux_cfg
        };
        assert!(build_provider(&unknown_cfg).is_err());
    }
}
