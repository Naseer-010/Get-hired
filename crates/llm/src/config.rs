use serde::{Deserialize, Serialize};

/// Configuration for an LLM provider
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LlmConfig {
    /// Provider type: "openai", "anthropic", "faux"
    pub provider: String,
    /// API key (can be set via env var)
    pub api_key: Option<String>,
    /// Base URL for the API (for OpenAI-compatible endpoints)
    pub base_url: Option<String>,
    /// Model name to use
    pub model: String,
    /// Maximum tokens in response
    pub max_tokens: u32,
    /// Temperature for generation
    pub temperature: f64,
    /// Whether this is the "cheap" model (for scoring) or "strong" model (for drafting)
    pub role: LlmRole,
    /// End-to-end deadline for each inference request.
    pub timeout_seconds: u64,
    /// Context capacity, including output and schema. Uses a conservative UTF-8 byte budget.
    pub context_window: u32,
    /// Disable native structured output for endpoints that only support JSON prompting.
    pub supports_structured_output: bool,
    /// Set false for completion-only endpoints.
    pub supports_embeddings: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmRole {
    /// Cheap model for scoring, filtering, classification
    Scoring,
    /// Strong model for drafting messages, research synthesis
    Drafting,
    /// Embedding model
    Embedding,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            provider: "openai".to_string(),
            api_key: None,
            base_url: None,
            model: "gpt-4o-mini".to_string(),
            max_tokens: 2048,
            temperature: 0.7,
            role: LlmRole::Drafting,
            timeout_seconds: 120,
            context_window: 32768,
            supports_structured_output: true,
            supports_embeddings: true,
        }
    }
}
