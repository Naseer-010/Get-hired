//! Provider-independent deadlines, explicit capabilities, and conservative context checks.
use crate::{
    config::{LlmConfig, LlmRole},
    provider::*,
};
use async_trait::async_trait;
use std::{sync::Arc, time::Duration};

pub(crate) struct GuardedProvider {
    pub inner: Arc<dyn LlmProvider>,
    pub config: LlmConfig,
}
impl GuardedProvider {
    pub fn validate(config: &LlmConfig) -> anyhow::Result<()> {
        anyhow::ensure!(
            config.timeout_seconds > 0,
            "LLM timeout_seconds must be positive"
        );
        anyhow::ensure!(
            config.context_window >= 128,
            "LLM context_window must be at least 128"
        );
        anyhow::ensure!(
            !config.model.trim().is_empty(),
            "LLM model must not be empty"
        );
        anyhow::ensure!(
            config.temperature.is_finite() && (0.0..=2.0).contains(&config.temperature),
            "LLM temperature must be in 0..=2"
        );
        if config.role == LlmRole::Embedding {
            anyhow::ensure!(
                config.supports_embeddings && !config.provider.eq_ignore_ascii_case("anthropic"),
                "Selected provider cannot supply embeddings"
            );
        } else {
            anyhow::ensure!(
                config.max_tokens > 0 && config.max_tokens < config.context_window,
                "LLM output budget must be positive and less than context_window"
            );
        }
        Ok(())
    }
    fn prepare(&self, mut request: CompletionRequest) -> anyhow::Result<CompletionRequest> {
        anyhow::ensure!(!request.messages.is_empty(), "Completion requires messages");
        let output = request
            .max_tokens
            .unwrap_or(self.config.max_tokens)
            .min(self.config.max_tokens);
        anyhow::ensure!(output > 0, "Completion output budget is zero");
        if !self.config.supports_structured_output {
            if let Some(schema) = request.json_schema.take() {
                request.messages.insert(
                    0,
                    ChatMessage::system(format!(
                        "Return only JSON matching this schema:\n{schema}"
                    )),
                );
            }
        }
        // One token per UTF-8 byte is intentionally pessimistic across tokenizers. Reject
        // oversized input instead of silently deleting evidence or instructions.
        let input = request
            .messages
            .iter()
            .map(|m| m.content.len().saturating_add(16))
            .sum::<usize>()
            + request
                .json_schema
                .as_ref()
                .map_or(0, |v| v.to_string().len())
            + request
                .stop
                .as_ref()
                .map_or(0, |s| s.iter().map(String::len).sum());
        anyhow::ensure!(input.saturating_add(output as usize).saturating_add(64) <= self.config.context_window as usize,
            "Context budget exceeded: conservative input {input} + output {output} + overhead 64 > {}. Shorten input or configure the model's actual context_window.", self.config.context_window);
        request.max_tokens = Some(output);
        Ok(request)
    }
}
#[async_trait]
impl LlmProvider for GuardedProvider {
    fn name(&self) -> &str {
        self.inner.name()
    }
    async fn complete(&self, request: CompletionRequest) -> anyhow::Result<CompletionResponse> {
        let request = self.prepare(request)?;
        let response = tokio::time::timeout(
            Duration::from_secs(self.config.timeout_seconds),
            self.inner.complete(request),
        )
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "Inference timed out after {} seconds",
                self.config.timeout_seconds
            )
        })??;
        anyhow::ensure!(
            !response.content.trim().is_empty(),
            "Model returned an empty completion"
        );
        if let Some(reason) = response.finish_reason.as_deref() {
            anyhow::ensure!(
                !["length", "max_tokens", "MAX_TOKENS", "SAFETY", "RECITATION"].contains(&reason),
                "Model did not finish safely: {reason}"
            );
        }
        Ok(response)
    }
    async fn embed(&self, request: EmbeddingRequest) -> anyhow::Result<EmbeddingResponse> {
        anyhow::ensure!(
            self.config.supports_embeddings
                && !self.config.provider.eq_ignore_ascii_case("anthropic"),
            "This provider does not support embeddings"
        );
        anyhow::ensure!(
            !request.texts.is_empty(),
            "Embedding requires at least one input"
        );
        for text in &request.texts {
            anyhow::ensure!(
                text.len().saturating_add(64) <= self.config.context_window as usize,
                "Embedding input exceeds context budget"
            );
        }
        let count = request.texts.len();
        let result = tokio::time::timeout(
            Duration::from_secs(self.config.timeout_seconds),
            self.inner.embed(request),
        )
        .await
        .map_err(|_| anyhow::anyhow!("Embedding request timed out"))??;
        anyhow::ensure!(
            result.embeddings.len() == count,
            "Embedding response count does not match input"
        );
        let dimensions = result.embeddings.first().map_or(0, Vec::len);
        anyhow::ensure!(
            dimensions > 0
                && result
                    .embeddings
                    .iter()
                    .all(|e| e.len() == dimensions && e.iter().all(|v| v.is_finite())),
            "Invalid embedding vectors"
        );
        Ok(result)
    }
    async fn health_check(&self) -> anyhow::Result<()> {
        tokio::time::timeout(
            Duration::from_secs(self.config.timeout_seconds),
            self.inner.health_check(),
        )
        .await
        .map_err(|_| anyhow::anyhow!("Provider health check timed out"))?
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::faux::FauxProvider;
    #[tokio::test]
    async fn rejects_overflow_and_caps_output_without_truncating_evidence() {
        let inner = Arc::new(FauxProvider::new());
        let provider = GuardedProvider {
            inner: inner.clone(),
            config: LlmConfig {
                context_window: 256,
                max_tokens: 50,
                ..Default::default()
            },
        };
        assert!(provider
            .complete(CompletionRequest::new(vec![ChatMessage::user(
                "x".repeat(200)
            )]))
            .await
            .is_err());
        assert!(inner.get_requests().is_empty());
        provider
            .complete(CompletionRequest::new(vec![ChatMessage::user("hello")]).with_max_tokens(100))
            .await
            .unwrap();
        assert_eq!(inner.get_requests()[0].max_tokens, Some(50));
    }
    #[tokio::test]
    async fn json_prompt_fallback_and_capability_validation() {
        let inner = Arc::new(FauxProvider::new());
        let provider = GuardedProvider {
            inner: inner.clone(),
            config: LlmConfig {
                supports_structured_output: false,
                ..Default::default()
            },
        };
        provider
            .complete(
                CompletionRequest::new(vec![ChatMessage::user("hi")])
                    .with_json_schema(serde_json::json!({"type":"object"})),
            )
            .await
            .unwrap();
        assert!(inner.get_requests()[0].json_schema.is_none());
        assert!(inner.get_requests()[0].messages[0]
            .content
            .contains("schema"));
        assert!(GuardedProvider::validate(&LlmConfig {
            provider: "anthropic".into(),
            role: LlmRole::Embedding,
            ..Default::default()
        })
        .is_err());
    }
}
