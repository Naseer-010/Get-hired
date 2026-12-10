//! Faux (mock) LLM provider for testing.
//!
//! Returns configurable canned responses, records all requests,
//! and can simulate latency and errors.

use async_trait::async_trait;
use std::sync::{Arc, Mutex};
use tracing::debug;

use crate::provider::*;

/// A mock LLM provider that returns configurable responses
pub struct FauxProvider {
    name: String,
    responses: Arc<Mutex<Vec<String>>>,
    request_log: Arc<Mutex<Vec<CompletionRequest>>>,
    embedding_dim: usize,
    delay_ms: u64,
    should_error: Arc<Mutex<bool>>,
}

impl FauxProvider {
    pub fn new() -> Self {
        Self {
            name: "faux".to_string(),
            responses: Arc::new(Mutex::new(vec![])),
            request_log: Arc::new(Mutex::new(vec![])),
            embedding_dim: 256,
            delay_ms: 0,
            should_error: Arc::new(Mutex::new(false)),
        }
    }

    /// Queue a response to be returned on the next complete() call
    pub fn queue_response(&self, response: impl Into<String>) {
        self.responses.lock().unwrap().push(response.into());
    }

    /// Queue multiple responses
    pub fn queue_responses(&self, responses: Vec<String>) {
        self.responses.lock().unwrap().extend(responses);
    }

    /// Get all recorded requests
    pub fn get_requests(&self) -> Vec<CompletionRequest> {
        self.request_log.lock().unwrap().clone()
    }

    /// Clear recorded requests
    pub fn clear_requests(&self) {
        self.request_log.lock().unwrap().clear();
    }

    /// Set a simulated delay in milliseconds
    pub fn set_delay(&mut self, ms: u64) {
        self.delay_ms = ms;
    }

    /// Set the embedding dimension
    pub fn set_embedding_dim(&mut self, dim: usize) {
        self.embedding_dim = dim;
    }

    /// Make the next call return an error
    pub fn set_error(&self, should_error: bool) {
        *self.should_error.lock().unwrap() = should_error;
    }

    /// Generate a default structured JSON response for scoring
    pub fn default_scoring_response() -> String {
        serde_json::json!({
            "score": 0.85,
            "reasons": [
                "Strong skills match",
                "Good location fit",
                "Interesting company stage"
            ]
        })
        .to_string()
    }

    /// Generate a default draft response
    pub fn default_draft_response() -> String {
        "Hi [Name],\n\nI noticed your recent [hook]. I've been working on [project] which tackles a similar challenge using [tech]. Would love to chat about how I could contribute to your team.\n\nBest,\n[User]".to_string()
    }
}

impl Default for FauxProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl LlmProvider for FauxProvider {
    fn name(&self) -> &str {
        &self.name
    }

    async fn complete(&self, request: CompletionRequest) -> anyhow::Result<CompletionResponse> {
        // Simulate delay
        if self.delay_ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(self.delay_ms)).await;
        }

        // Check if we should error
        if *self.should_error.lock().unwrap() {
            *self.should_error.lock().unwrap() = false;
            anyhow::bail!("Faux provider simulated error");
        }

        // Log the request
        self.request_log.lock().unwrap().push(request.clone());

        // Pop a queued response or generate a default
        let content = {
            let mut responses = self.responses.lock().unwrap();
            if responses.is_empty() {
                debug!("No queued responses, using default");
                Self::default_draft_response()
            } else {
                responses.remove(0)
            }
        };

        let token_count = content.split_whitespace().count() as u32;

        Ok(CompletionResponse {
            content,
            model: "faux-model".to_string(),
            usage: TokenUsage {
                prompt_tokens: 100,
                completion_tokens: token_count,
                total_tokens: 100 + token_count,
            },
            finish_reason: Some("stop".to_string()),
        })
    }

    async fn embed(&self, request: EmbeddingRequest) -> anyhow::Result<EmbeddingResponse> {
        if self.delay_ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(self.delay_ms)).await;
        }

        // Generate deterministic fake embeddings based on input text
        let embeddings: Vec<Vec<f64>> = request
            .texts
            .iter()
            .map(|text| {
                let mut embedding = vec![0.0f64; self.embedding_dim];
                for (i, byte) in text.bytes().enumerate() {
                    embedding[i % self.embedding_dim] += (byte as f64) / 255.0;
                }
                // Normalize
                let magnitude: f64 = embedding.iter().map(|x| x * x).sum::<f64>().sqrt();
                if magnitude > 0.0 {
                    embedding.iter_mut().for_each(|x| *x /= magnitude);
                }
                embedding
            })
            .collect();

        Ok(EmbeddingResponse {
            embeddings,
            model: "faux-embedding".to_string(),
            usage: TokenUsage {
                prompt_tokens: request.texts.len() as u32 * 10,
                completion_tokens: 0,
                total_tokens: request.texts.len() as u32 * 10,
            },
        })
    }

    async fn health_check(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_faux_default_response() {
        let provider = FauxProvider::new();
        let request = CompletionRequest::new(vec![ChatMessage::user("test")]);
        let response = provider.complete(request).await.unwrap();
        assert!(!response.content.is_empty());
        assert_eq!(response.model, "faux-model");
    }

    #[tokio::test]
    async fn test_faux_queued_response() {
        let provider = FauxProvider::new();
        provider.queue_response("Custom response");
        let request = CompletionRequest::new(vec![ChatMessage::user("test")]);
        let response = provider.complete(request).await.unwrap();
        assert_eq!(response.content, "Custom response");
    }

    #[tokio::test]
    async fn test_faux_request_logging() {
        let provider = FauxProvider::new();
        let request = CompletionRequest::new(vec![ChatMessage::user("logged request")]);
        provider.complete(request).await.unwrap();
        let requests = provider.get_requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].messages[0].content, "logged request");
    }

    #[tokio::test]
    async fn test_faux_error_simulation() {
        let provider = FauxProvider::new();
        provider.set_error(true);
        let request = CompletionRequest::new(vec![ChatMessage::user("test")]);
        assert!(provider.complete(request).await.is_err());
    }

    #[tokio::test]
    async fn test_faux_embeddings() {
        let provider = FauxProvider::new();
        let request = EmbeddingRequest {
            texts: vec!["hello world".to_string()],
            model: None,
        };
        let response = provider.embed(request).await.unwrap();
        assert_eq!(response.embeddings.len(), 1);
        assert_eq!(response.embeddings[0].len(), 256);

        // Check normalization
        let magnitude: f64 = response.embeddings[0]
            .iter()
            .map(|x| x * x)
            .sum::<f64>()
            .sqrt();
        assert!((magnitude - 1.0).abs() < 0.001);
    }
}
