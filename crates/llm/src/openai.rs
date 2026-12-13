//! OpenAI-compatible LLM provider.
//!
//! Works with any OpenAI-compatible API endpoint including:
//! - OpenAI (`https://api.openai.com/v1`)
//! - OpenRouter (`https://openrouter.ai/api/v1`)
//! - Gemini OpenAI-compat (`https://generativelanguage.googleapis.com/v1beta/openai`)
//! - Ollama (`http://localhost:11434/v1`)
//! - Any other OpenAI-compatible endpoint

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracing::{debug, instrument};

use crate::config::LlmConfig;
use crate::provider::*;

pub struct OpenAiProvider {
    client: Client,
    config: LlmConfig,
}

impl OpenAiProvider {
    pub fn new(config: LlmConfig) -> anyhow::Result<Self> {
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(config.timeout_seconds))
            .build()?;
        Ok(Self { client, config })
    }

    /// Resolve effective base URL based on configured `base_url` or provider alias.
    pub fn base_url(&self) -> String {
        let raw = self.config.base_url.as_deref().unwrap_or_else(|| {
            match self.config.provider.to_lowercase().as_str() {
                "openrouter" => "https://openrouter.ai/api/v1",
                "ollama" => "http://localhost:11434/v1",
                "gemini" => "https://generativelanguage.googleapis.com/v1beta/openai",
                _ => "https://api.openai.com/v1",
            }
        });
        raw.trim_end_matches('/').to_string()
    }

    fn is_local_endpoint(&self) -> bool {
        let base = self.base_url();
        base.contains("localhost")
            || base.contains("127.0.0.1")
            || self.config.provider.eq_ignore_ascii_case("ollama")
    }

    fn api_key(&self) -> anyhow::Result<Option<String>> {
        if let Some(ref key) = self.config.api_key {
            if !key.trim().is_empty() {
                return Ok(Some(key.clone()));
            }
        }

        let env_var = match self.config.provider.to_lowercase().as_str() {
            "openrouter" => "OPENROUTER_API_KEY",
            "gemini" => "GEMINI_API_KEY",
            _ => "OPENAI_API_KEY",
        };

        if let Ok(val) = std::env::var(env_var) {
            if !val.trim().is_empty() {
                return Ok(Some(val));
            }
        }

        // Fallback to OPENAI_API_KEY even for custom base URLs
        if env_var != "OPENAI_API_KEY" {
            if let Ok(val) = std::env::var("OPENAI_API_KEY") {
                if !val.trim().is_empty() {
                    return Ok(Some(val));
                }
            }
        }

        if self.is_local_endpoint() {
            return Ok(None);
        }

        anyhow::bail!(
            "No API key configured for provider '{}'. Set api_key in config.toml or {} env var",
            self.config.provider,
            env_var
        )
    }
}

#[derive(Serialize)]
struct OaiChatRequest {
    model: String,
    messages: Vec<OaiMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    response_format: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning: Option<Value>,
}

#[derive(Serialize)]
struct OaiMessage {
    role: String,
    content: String,
}

#[derive(Deserialize)]
struct OaiChatResponse {
    choices: Vec<OaiChoice>,
    model: String,
    usage: Option<OaiUsage>,
}

#[derive(Deserialize)]
struct OaiChoice {
    message: OaiReply,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct OaiReply {
    content: Option<String>,
    reasoning: Option<Value>,
    reasoning_details: Option<Value>,
}

#[derive(Deserialize)]
struct OaiUsage {
    prompt_tokens: u32,
    completion_tokens: u32,
    total_tokens: u32,
}

#[derive(Serialize)]
struct OaiEmbeddingRequest {
    model: String,
    input: Vec<String>,
}

#[derive(Deserialize)]
struct OaiEmbeddingResponse {
    data: Vec<OaiEmbeddingData>,
    model: String,
    usage: Option<OaiUsage>,
}

#[derive(Deserialize)]
struct OaiEmbeddingData {
    embedding: Vec<f64>,
}

#[async_trait]
impl LlmProvider for OpenAiProvider {
    fn name(&self) -> &str {
        &self.config.provider
    }

    #[instrument(skip(self, request), fields(model = %self.config.model))]
    async fn complete(&self, request: CompletionRequest) -> anyhow::Result<CompletionResponse> {
        let api_key = self.api_key()?;
        let url = format!("{}/chat/completions", self.base_url());

        let messages: Vec<OaiMessage> = request
            .messages
            .iter()
            .map(|m| OaiMessage {
                role: match m.role {
                    MessageRole::System => "system".to_string(),
                    MessageRole::User => "user".to_string(),
                    MessageRole::Assistant => "assistant".to_string(),
                },
                content: m.content.clone(),
            })
            .collect();

        let response_format = request.json_schema.as_ref().map(|schema| {
            serde_json::json!({
                "type": "json_schema",
                "json_schema": {
                    "name": "response",
                    "schema": schema
                }
            })
        });

        let mut oai_request = OaiChatRequest {
            model: self.config.model.clone(),
            messages,
            max_tokens: request.max_tokens.or(Some(self.config.max_tokens)),
            temperature: request.temperature.or(Some(self.config.temperature)),
            response_format,
            stop: request.stop,
            reasoning: None,
        };

        debug!("Sending completion request to {}", url);

        let (model, usage, finish_reason, content) = loop {
            let mut req_builder = self.client.post(&url).json(&oai_request);
            if let Some(key) = &api_key {
                req_builder = req_builder.bearer_auth(key);
            }
            let response = req_builder.send().await?;
            if !response.status().is_success() {
                let status = response.status();
                let body = response.text().await.unwrap_or_default();
                anyhow::bail!("OpenAI-compatible API error ({}): {}", status, body);
            }

            let completion: OaiChatResponse = response.json().await?;
            let choice = completion
                .choices
                .into_iter()
                .next()
                .ok_or_else(|| anyhow::anyhow!("No choices in response"))?;
            if let Some(content) = choice.message.content.filter(|s| !s.trim().is_empty()) {
                break (
                    completion.model,
                    completion.usage,
                    choice.finish_reason,
                    content,
                );
            }

            // OpenRouter reasoning can consume the entire output allowance before any answer.
            let has_reasoning = choice
                .message
                .reasoning
                .as_ref()
                .and_then(Value::as_str)
                .is_some_and(|text| !text.trim().is_empty())
                || choice
                    .message
                    .reasoning_details
                    .as_ref()
                    .and_then(Value::as_array)
                    .is_some_and(|details| !details.is_empty());
            if self.name().eq_ignore_ascii_case("openrouter")
                && oai_request.reasoning.is_none()
                && choice.finish_reason.as_deref() == Some("length")
                && has_reasoning
            {
                debug!("Retrying an empty token-limited reply with lower reasoning effort");
                oai_request.reasoning = Some(serde_json::json!({ "effort": "low" }));
                continue;
            }

            let reason = choice.finish_reason.as_deref().unwrap_or("unspecified");
            if reason == "length" {
                anyhow::bail!(
                    "{} model {} reached its output limit before returning text. Increase the model's max_tokens or choose another model.",
                    self.name(), self.config.model
                );
            }
            anyhow::bail!(
                "{} model {} returned no text (finish reason: {}). Retry or choose another model.",
                self.name(),
                self.config.model,
                reason
            );
        };

        let usage = usage
            .map(|u| TokenUsage {
                prompt_tokens: u.prompt_tokens,
                completion_tokens: u.completion_tokens,
                total_tokens: u.total_tokens,
            })
            .unwrap_or_default();

        Ok(CompletionResponse {
            content,
            model,
            usage,
            finish_reason,
        })
    }

    #[instrument(skip(self, request), fields(model = %self.config.model))]
    async fn embed(&self, request: EmbeddingRequest) -> anyhow::Result<EmbeddingResponse> {
        let api_key = self.api_key()?;
        let url = format!("{}/embeddings", self.base_url());

        let model = request.model.unwrap_or_else(|| self.config.model.clone());

        let oai_request = OaiEmbeddingRequest {
            model: model.clone(),
            input: request.texts,
        };

        let mut req_builder = self
            .client
            .post(&url)
            .header("Content-Type", "application/json")
            .json(&oai_request);

        if let Some(key) = api_key {
            req_builder = req_builder.header("Authorization", format!("Bearer {}", key));
        }

        let response = req_builder.send().await?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            anyhow::bail!(
                "OpenAI-compatible embedding API error ({}): {}",
                status,
                body
            );
        }

        let oai_response: OaiEmbeddingResponse = response.json().await?;
        let usage = oai_response
            .usage
            .map(|u| TokenUsage {
                prompt_tokens: u.prompt_tokens,
                completion_tokens: u.completion_tokens,
                total_tokens: u.total_tokens,
            })
            .unwrap_or_default();

        Ok(EmbeddingResponse {
            embeddings: oai_response.data.into_iter().map(|d| d.embedding).collect(),
            model: oai_response.model,
            usage,
        })
    }

    async fn health_check(&self) -> anyhow::Result<()> {
        let api_key = self.api_key()?;
        let url = format!("{}/models", self.base_url());

        let mut req_builder = self.client.get(&url);
        if let Some(key) = api_key {
            req_builder = req_builder.header("Authorization", format!("Bearer {}", key));
        }

        let response = req_builder.send().await?;

        if response.status().is_success() {
            Ok(())
        } else {
            anyhow::bail!("Health check failed: {}", response.status())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::LlmRole;

    #[test]
    fn test_provider_base_url_resolution() {
        let cfg = LlmConfig {
            provider: "openrouter".to_string(),
            api_key: Some("sk-or-test".to_string()),
            base_url: None,
            model: "anthropic/claude-3.5-sonnet".to_string(),
            max_tokens: 1024,
            temperature: 0.7,
            role: LlmRole::Drafting,
            ..LlmConfig::default()
        };
        let p = OpenAiProvider::new(cfg).unwrap();
        assert_eq!(p.base_url(), "https://openrouter.ai/api/v1");

        let ollama_cfg = LlmConfig {
            provider: "ollama".to_string(),
            api_key: None,
            base_url: None,
            model: "llama3".to_string(),
            max_tokens: 1024,
            temperature: 0.7,
            role: LlmRole::Scoring,
            ..LlmConfig::default()
        };
        let ollama = OpenAiProvider::new(ollama_cfg).unwrap();
        assert_eq!(ollama.base_url(), "http://localhost:11434/v1");
        assert!(ollama.api_key().unwrap().is_none());
    }
}
