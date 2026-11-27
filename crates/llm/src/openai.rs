//! OpenAI-compatible LLM provider.
//!
//! Works with any OpenAI-compatible API endpoint including:
//! - OpenAI (api.openai.com)
//! - OpenRouter (openrouter.ai/api)
//! - Ollama (localhost:11434)
//! - Any other compatible endpoint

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
            .timeout(std::time::Duration::from_secs(120))
            .build()?;
        Ok(Self { client, config })
    }

    fn base_url(&self) -> &str {
        self.config.base_url.as_deref().unwrap_or("https://api.openai.com/v1")
    }

    fn api_key(&self) -> anyhow::Result<String> {
        self.config.api_key.clone()
            .or_else(|| std::env::var("OPENAI_API_KEY").ok())
            .ok_or_else(|| anyhow::anyhow!("No API key configured. Set api_key in config or OPENAI_API_KEY env var"))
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
}

#[derive(Serialize, Deserialize)]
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
    message: OaiMessage,
    finish_reason: Option<String>,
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
    usage: OaiUsage,
}

#[derive(Deserialize)]
struct OaiEmbeddingData {
    embedding: Vec<f64>,
}

#[async_trait]
impl LlmProvider for OpenAiProvider {
    fn name(&self) -> &str {
        "openai"
    }

    #[instrument(skip(self, request), fields(model = %self.config.model))]
    async fn complete(&self, request: CompletionRequest) -> anyhow::Result<CompletionResponse> {
        let api_key = self.api_key()?;
        let url = format!("{}/chat/completions", self.base_url());

        let messages: Vec<OaiMessage> = request.messages.iter().map(|m| {
            OaiMessage {
                role: match m.role {
                    MessageRole::System => "system".to_string(),
                    MessageRole::User => "user".to_string(),
                    MessageRole::Assistant => "assistant".to_string(),
                },
                content: m.content.clone(),
            }
        }).collect();

        let response_format = request.json_schema.as_ref().map(|schema| {
            serde_json::json!({
                "type": "json_schema",
                "json_schema": {
                    "name": "response",
                    "schema": schema
                }
            })
        });

        let oai_request = OaiChatRequest {
            model: self.config.model.clone(),
            messages,
            max_tokens: request.max_tokens.or(Some(self.config.max_tokens)),
            temperature: request.temperature.or(Some(self.config.temperature)),
            response_format,
            stop: request.stop,
        };

        debug!("Sending completion request to {}", url);

        let response = self.client
            .post(&url)
            .header("Authorization", format!("Bearer {}", api_key))
            .header("Content-Type", "application/json")
            .json(&oai_request)
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            anyhow::bail!("OpenAI API error ({}): {}", status, body);
        }

        let oai_response: OaiChatResponse = response.json().await?;

        let choice = oai_response.choices.into_iter().next()
            .ok_or_else(|| anyhow::anyhow!("No choices in response"))?;

        let usage = oai_response.usage.map(|u| TokenUsage {
            prompt_tokens: u.prompt_tokens,
            completion_tokens: u.completion_tokens,
            total_tokens: u.total_tokens,
        }).unwrap_or_default();

        Ok(CompletionResponse {
            content: choice.message.content,
            model: oai_response.model,
            usage,
            finish_reason: choice.finish_reason,
        })
    }

    #[instrument(skip(self, request), fields(model = %self.config.model))]
    async fn embed(&self, request: EmbeddingRequest) -> anyhow::Result<EmbeddingResponse> {
        let api_key = self.api_key()?;
        let url = format!("{}/embeddings", self.base_url());

        let model = request.model.unwrap_or_else(|| "text-embedding-3-small".to_string());

        let oai_request = OaiEmbeddingRequest {
            model: model.clone(),
            input: request.texts,
        };

        let response = self.client
            .post(&url)
            .header("Authorization", format!("Bearer {}", api_key))
            .header("Content-Type", "application/json")
            .json(&oai_request)
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            anyhow::bail!("OpenAI embedding API error ({}): {}", status, body);
        }

        let oai_response: OaiEmbeddingResponse = response.json().await?;

        Ok(EmbeddingResponse {
            embeddings: oai_response.data.into_iter().map(|d| d.embedding).collect(),
            model: oai_response.model,
            usage: TokenUsage {
                prompt_tokens: oai_response.usage.prompt_tokens,
                completion_tokens: oai_response.usage.completion_tokens,
                total_tokens: oai_response.usage.total_tokens,
            },
        })
    }

    async fn health_check(&self) -> anyhow::Result<()> {
        let api_key = self.api_key()?;
        let url = format!("{}/models", self.base_url());

        let response = self.client
            .get(&url)
            .header("Authorization", format!("Bearer {}", api_key))
            .send()
            .await?;

        if response.status().is_success() {
            Ok(())
        } else {
            anyhow::bail!("Health check failed: {}", response.status())
        }
    }
}
