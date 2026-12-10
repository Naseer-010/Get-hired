//! Native Gemini Developer API adapter (generateContent and embedContent).
//! Protocol reference: https://ai.google.dev/api/generate-content and /api/embeddings.
use crate::{config::LlmConfig, provider::*};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};

pub struct GeminiProvider {
    client: Client,
    config: LlmConfig,
}
impl GeminiProvider {
    pub fn new(config: LlmConfig) -> anyhow::Result<Self> {
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(config.timeout_seconds))
            .build()?;
        Ok(Self { client, config })
    }
    fn base_url(&self) -> &str {
        self.config
            .base_url
            .as_deref()
            .unwrap_or("https://generativelanguage.googleapis.com/v1beta")
            .trim_end_matches('/')
    }
    fn api_key(&self) -> anyhow::Result<String> {
        self.config
            .api_key
            .clone()
            .or_else(|| std::env::var("GEMINI_API_KEY").ok())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| anyhow::anyhow!("Set GEMINI_API_KEY or this provider's api_key"))
    }
    fn payload(&self, request: CompletionRequest) -> Value {
        let systems: Vec<Value> = request
            .messages
            .iter()
            .filter(|m| m.role == MessageRole::System)
            .map(|m| json!({"text":m.content}))
            .collect();
        let contents: Vec<Value> = request.messages.iter().filter(|m| m.role != MessageRole::System).map(|m| json!({
            "role":if m.role == MessageRole::Assistant {"model"} else {"user"}, "parts":[{"text":m.content}]
        })).collect();
        let mut generation = json!({"maxOutputTokens":request.max_tokens.unwrap_or(self.config.max_tokens),"temperature":request.temperature.unwrap_or(self.config.temperature)});
        if let Some(schema) = request.json_schema {
            generation["responseMimeType"] = json!("application/json");
            generation["responseJsonSchema"] = schema;
        }
        if let Some(stop) = request.stop {
            generation["stopSequences"] = json!(stop);
        }
        let mut body = json!({"contents":contents,"generationConfig":generation});
        if !systems.is_empty() {
            body["systemInstruction"] = json!({"parts":systems});
        }
        body
    }
    async fn post(&self, model: &str, method: &str, payload: Value) -> anyhow::Result<Value> {
        let model = model.trim_start_matches("models/");
        anyhow::ensure!(
            !model.is_empty()
                && model
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')),
            "Invalid Gemini model identifier"
        );
        let response = self
            .client
            .post(format!("{}/models/{}:{}", self.base_url(), model, method))
            .header("x-goog-api-key", self.api_key()?)
            .json(&payload)
            .send()
            .await?;
        let status = response.status();
        anyhow::ensure!(status.is_success(), "Gemini API returned HTTP {}", status);
        Ok(response.json().await?)
    }
}
#[async_trait]
impl LlmProvider for GeminiProvider {
    fn name(&self) -> &str {
        "gemini-native"
    }
    async fn complete(&self, request: CompletionRequest) -> anyhow::Result<CompletionResponse> {
        let value = self
            .post(&self.config.model, "generateContent", self.payload(request))
            .await?;
        let candidate = value["candidates"]
            .as_array()
            .and_then(|a| a.first())
            .ok_or_else(|| anyhow::anyhow!("Gemini returned no candidates (possibly blocked)"))?;
        let content = candidate["content"]["parts"]
            .as_array()
            .map(|parts| {
                parts
                    .iter()
                    .filter(|p| p["thought"] != true)
                    .filter_map(|p| p["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("")
            })
            .unwrap_or_default();
        anyhow::ensure!(!content.trim().is_empty(), "Gemini returned no text");
        let usage = &value["usageMetadata"];
        Ok(CompletionResponse {
            content,
            model: value["modelVersion"]
                .as_str()
                .unwrap_or(&self.config.model)
                .into(),
            finish_reason: candidate["finishReason"].as_str().map(str::to_string),
            usage: TokenUsage {
                prompt_tokens: usage["promptTokenCount"].as_u64().unwrap_or(0) as u32,
                completion_tokens: usage["candidatesTokenCount"].as_u64().unwrap_or(0) as u32,
                total_tokens: usage["totalTokenCount"].as_u64().unwrap_or(0) as u32,
            },
        })
    }
    async fn embed(&self, request: EmbeddingRequest) -> anyhow::Result<EmbeddingResponse> {
        let model = request.model.unwrap_or_else(|| self.config.model.clone());
        let mut embeddings = Vec::new();
        for text in request.texts {
            let value = self.post(&model, "embedContent", json!({"model":format!("models/{}",model.trim_start_matches("models/")),"content":{"parts":[{"text":text}]}})).await?;
            let vector: Vec<f64> = serde_json::from_value(value["embedding"]["values"].clone())?;
            anyhow::ensure!(
                !vector.is_empty() && vector.iter().all(|v| v.is_finite()),
                "Invalid Gemini embedding"
            );
            embeddings.push(vector);
        }
        Ok(EmbeddingResponse {
            embeddings,
            model,
            usage: TokenUsage::default(),
        })
    }
    async fn health_check(&self) -> anyhow::Result<()> {
        match self.config.role {
            crate::config::LlmRole::Embedding => {
                self.embed(EmbeddingRequest {
                    texts: vec!["health check".into()],
                    model: None,
                })
                .await?;
            }
            _ => {
                self.complete(
                    CompletionRequest::new(vec![ChatMessage::user("Reply OK")]).with_max_tokens(16),
                )
                .await?;
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn translates_roles_system_and_native_schema() {
        let provider = GeminiProvider::new(LlmConfig::default()).unwrap();
        let body = provider.payload(
            CompletionRequest::new(vec![
                ChatMessage::system("instructions"),
                ChatMessage::user("question"),
                ChatMessage::assistant("answer"),
            ])
            .with_json_schema(json!({"type":"object"}))
            .with_max_tokens(42),
        );
        assert_eq!(
            body["systemInstruction"]["parts"][0]["text"],
            "instructions"
        );
        assert_eq!(body["contents"][1]["role"], "model");
        assert_eq!(body["generationConfig"]["maxOutputTokens"], 42);
        assert_eq!(
            body["generationConfig"]["responseJsonSchema"]["type"],
            "object"
        );
    }
    #[tokio::test]
    async fn reads_native_response_via_local_http() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = vec![0; 8192];
            let n = socket.read(&mut buffer).await.unwrap();
            let request = String::from_utf8_lossy(&buffer[..n]);
            assert!(request.starts_with("POST /models/test:generateContent"));
            assert!(request.contains("x-goog-api-key: test-key"));
            let body = r#"{"candidates":[{"content":{"parts":[{"text":"hidden","thought":true},{"text":"ok"}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":2,"candidatesTokenCount":1,"totalTokenCount":3}}"#;
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{}",body.len(),body).as_bytes()).await.unwrap();
        });
        let provider = GeminiProvider::new(LlmConfig {
            model: "test".into(),
            api_key: Some("test-key".into()),
            base_url: Some(format!("http://{address}")),
            ..Default::default()
        })
        .unwrap();
        let result = provider
            .complete(CompletionRequest::new(vec![ChatMessage::user("hi")]))
            .await
            .unwrap();
        assert_eq!(result.content, "ok");
        assert_eq!(result.usage.total_tokens, 3);
        server.await.unwrap();
    }
}
