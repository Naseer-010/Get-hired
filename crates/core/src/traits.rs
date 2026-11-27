use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::pin::Pin;
use tokio_stream::Stream;

use crate::events::PipelineEvent;
use crate::types::*;

/// A source of job opportunities / startups.
#[async_trait]
pub trait Source: Send + Sync {
    /// Unique name for this source.
    fn name(&self) -> &str;

    /// Fetch opportunities from this source.
    async fn fetch(&self, ctx: &SourceContext) -> anyhow::Result<Vec<Opportunity>>;
}

/// Context passed to sources during fetching.
#[derive(Debug, Clone)]
pub struct SourceContext {
    pub last_fetch: Option<chrono::DateTime<chrono::Utc>>,
    pub max_results: usize,
    pub filters: Vec<String>,
}

impl Default for SourceContext {
    fn default() -> Self {
        Self {
            last_fetch: None,
            max_results: 100,
            filters: vec![],
        }
    }
}

/// A tool that the LLM can invoke (MCP-compatible schema).
#[async_trait]
pub trait Tool: Send + Sync {
    /// Tool name.
    fn name(&self) -> &str;

    /// JSON Schema describing the tool's parameters.
    fn schema(&self) -> ToolSchema;

    /// Execute the tool with the given arguments.
    async fn call(&self, args: Value) -> anyhow::Result<Value>;
}

/// Schema for a tool's parameters.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSchema {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// Hook into pipeline events to annotate, modify, or veto.
pub trait Hook: Send + Sync {
    /// React to a pipeline event.
    fn on(&self, event: &PipelineEvent) -> HookAction;
}

/// Action a hook can take in response to a pipeline event.
#[derive(Debug, Clone)]
pub enum HookAction {
    /// Continue processing with no changes.
    Continue,
    /// Annotate the event with extra data.
    Annotate(Value),
    /// Modify the event data.
    Modify(Value),
    /// Veto / cancel this pipeline step.
    Veto(String),
}

/// A communication channel (Telegram, CLI, etc.).
#[async_trait]
pub trait Channel: Send + Sync {
    /// Send an outbound message.
    async fn send(&self, message: Outbound) -> anyhow::Result<()>;

    /// Stream of inbound events from this channel.
    fn events(&self) -> Pin<Box<dyn Stream<Item = Inbound> + Send>>;
}

/// Outbound message to a channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Outbound {
    pub kind: OutboundKind,
    pub text: String,
    pub buttons: Vec<InlineButton>,
    pub metadata: Option<Value>,
}

/// The kind of outbound message.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutboundKind {
    Digest,
    ApprovalRequest,
    CaptchaAlert,
    StatusUpdate,
    Error,
}

/// An inline button attached to an outbound message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InlineButton {
    pub label: String,
    pub callback_data: String,
}

/// Inbound event from a channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Inbound {
    pub kind: InboundKind,
    pub data: Option<String>,
    pub from: String,
}

/// The kind of inbound event.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboundKind {
    Approve,
    Edit,
    Skip,
    Pause,
    Resume,
    Command(String),
    Text,
}
