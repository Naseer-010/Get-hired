//! Model Context Protocol (MCP) client and server integration powered by `rmcp`.
//!
//! - **MCP Client (`McpClientManager`, `McpToolAdapter`)**: connects over stdio to
//!   configured external MCP servers (`TokioChildProcess`), discovers their tools,
//!   and wraps them into [`get_hired_core::traits::Tool`] inside [`PluginRegistry`].
//! - **MCP Server (`GetHiredMcpServer`)**: exposes read-only `get-hired` workspace
//!   tools over stdio (`rmcp`) for Claude Desktop, Cursor, or Antigravity hosts.
//!   Intentionally exposes ZERO un-gated `send_email` or `submit_application` tools.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ContentBlock, ServerCapabilities, ServerConfig,
    Tool as McpModelTool,
};
use rmcp::service::RunningService;
use rmcp::transport::{ConfigureCommandExt, TokioChildProcess};
use rmcp::{
    tool, tool_handler, tool_router, ErrorData as McpError, RoleClient, ServerHandler, ServiceExt,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::process::Command;
use tokio::sync::Mutex;
use tracing::{info, warn};

use get_hired_core::traits::{Tool, ToolSchema};

use crate::registry::{PluginManifest, PluginRegistry, ToolSafety};

/// Configuration for a single external MCP stdio server.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct McpServerSpec {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// When `true` (default), discovered tools are exposed as `ToolSafety::ReadOnly`
    /// and may assist dossier research. Set `false` to prevent untrusted research use.
    pub read_only: bool,
    pub enabled: bool,
}

impl Default for McpServerSpec {
    fn default() -> Self {
        Self {
            name: String::new(),
            command: String::new(),
            args: Vec::new(),
            env: BTreeMap::new(),
            read_only: true,
            enabled: true,
        }
    }
}

/// Read-only workspace backend exposed through [`GetHiredMcpServer`].
///
/// Keeps `get-hired-plugin-api` decoupled from SQLite (`get-hired-store`), while
/// preventing un-gated mutation/send endpoints inside MCP hosts.
#[async_trait]
pub trait McpWorkspaceBackend: Send + Sync {
    async fn status_json(&self) -> anyhow::Result<Value>;
    async fn list_opportunities(
        &self,
        stage: Option<String>,
        limit: usize,
    ) -> anyhow::Result<Value>;
    async fn search_evidence(&self, query: String, limit: usize) -> anyhow::Result<Value>;
    async fn list_drafts(&self, status: Option<String>, limit: usize) -> anyhow::Result<Value>;
    async fn list_applications(
        &self,
        status: Option<String>,
        limit: usize,
    ) -> anyhow::Result<Value>;
    async fn list_answer_bank(&self) -> anyhow::Result<Value>;
}

type McpClientHandle = Arc<RunningService<RoleClient, ()>>;

/// Wraps a discovered remote `rmcp` tool into `get-hired`'s frozen [`Tool`] trait.
pub struct McpToolAdapter {
    server_name: String,
    full_name: String,
    remote_name: String,
    schema: ToolSchema,
    client: McpClientHandle,
}

impl McpToolAdapter {
    pub fn from_remote(server_name: &str, remote: &McpModelTool, client: McpClientHandle) -> Self {
        let remote_name = remote.name.to_string();
        let full_name = format!("mcp__{}__{}", server_name, remote_name);
        let description = remote
            .description
            .as_deref()
            .unwrap_or("External MCP tool")
            .to_string();
        let parameters = Value::Object((*remote.input_schema).clone());

        Self {
            server_name: server_name.to_string(),
            full_name: full_name.clone(),
            remote_name,
            schema: ToolSchema {
                name: full_name,
                description,
                parameters,
            },
            client,
        }
    }

    pub fn server_name(&self) -> &str {
        &self.server_name
    }

    pub fn remote_name(&self) -> &str {
        &self.remote_name
    }
}

#[async_trait]
impl Tool for McpToolAdapter {
    fn name(&self) -> &str {
        &self.full_name
    }

    fn schema(&self) -> ToolSchema {
        self.schema.clone()
    }

    async fn call(&self, args: Value) -> anyhow::Result<Value> {
        let mut params = CallToolRequestParams::new(self.remote_name.clone());
        if let Value::Object(map) = args {
            if !map.is_empty() {
                params = params.with_arguments(map);
            }
        }
        let result = self.client.call_tool(params).await?;
        let text_parts: Vec<String> = result
            .content
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Text(t) => Some(t.text.clone()),
                _ => None,
            })
            .collect();
        let combined = text_parts.join("\n");

        if result.is_error == Some(true) {
            anyhow::bail!("MCP tool '{}' error: {}", self.full_name, combined);
        }

        if let Some(structured) = result.structured_content {
            return Ok(structured);
        }

        if let Ok(parsed) = serde_json::from_str::<Value>(&combined) {
            return Ok(parsed);
        }

        Ok(Value::String(combined))
    }
}

/// Manages active child-process MCP client sessions and bridges their tools into [`PluginRegistry`].
#[derive(Default)]
pub struct McpClientManager {
    sessions: Mutex<Vec<(String, McpClientHandle)>>,
}

impl McpClientManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Spawn a child-process MCP server, list tools, register them into `registry`, and return adapters.
    pub async fn connect_server(
        &self,
        spec: &McpServerSpec,
        registry: Option<&mut PluginRegistry>,
    ) -> anyhow::Result<Vec<Arc<McpToolAdapter>>> {
        if !spec.enabled {
            return Ok(vec![]);
        }
        if spec.command.trim().is_empty() {
            anyhow::bail!("MCP server '{}' has an empty command", spec.name);
        }

        let spec_args = spec.args.clone();
        let spec_env = spec.env.clone();
        let transport = TokioChildProcess::new(Command::new(&spec.command).configure(|cmd| {
            cmd.args(&spec_args);
            for (k, v) in &spec_env {
                cmd.env(k, v);
            }
        }))?;

        let client = Arc::new(().serve(transport).await?);
        let remote_tools = client.list_all_tools().await?;
        info!(
            server = %spec.name,
            tool_count = remote_tools.len(),
            read_only = spec.read_only,
            "Connected external MCP server"
        );

        let safety = if spec.read_only {
            ToolSafety::ReadOnly
        } else {
            ToolSafety::Gated
        };

        let mut adapters = Vec::with_capacity(remote_tools.len());
        let mut reg_opt = registry;
        for rt in &remote_tools {
            let adapter = Arc::new(McpToolAdapter::from_remote(&spec.name, rt, client.clone()));
            if let Some(ref mut reg) = reg_opt {
                let manifest = PluginManifest::mcp_tool(
                    &spec.name,
                    rt.name.as_ref(),
                    adapter.schema.description.clone(),
                    spec.read_only,
                );
                reg.register_tool(adapter.clone(), safety, manifest);
            }
            adapters.push(adapter);
        }

        self.sessions.lock().await.push((spec.name.clone(), client));

        Ok(adapters)
    }

    /// Connect all enabled servers, logging warnings for failed optional servers without aborting startup.
    pub async fn connect_all(
        &self,
        specs: &[McpServerSpec],
        registry: &mut PluginRegistry,
    ) -> Vec<String> {
        let mut warnings = Vec::new();
        for spec in specs.iter().filter(|s| s.enabled) {
            if let Err(e) = self.connect_server(spec, Some(registry)).await {
                let msg = format!("Failed to connect MCP server '{}': {}", spec.name, e);
                warn!("{}", msg);
                warnings.push(msg);
            }
        }
        warnings
    }

    pub async fn session_count(&self) -> usize {
        self.sessions.lock().await.len()
    }
}

#[derive(Debug, Deserialize, JsonSchema, Default)]
pub struct ListOpportunitiesArgs {
    /// Optional stage filter: discovered, scored, researched, pending_approval, approved, completed, skipped
    pub stage: Option<String>,
    /// Maximum opportunities to return (default: 20, max: 100)
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema, Default)]
pub struct SearchEvidenceArgs {
    /// Keyword query against candidate evidence claims (e.g. "Rust", "distributed", "latency")
    pub query: String,
    /// Maximum evidence entries to return (default: 10, max: 50)
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema, Default)]
pub struct ListByStatusArgs {
    /// Optional status filter (e.g. pending_approval, sent, submitted, skipped)
    pub status: Option<String>,
    /// Maximum rows to return (default: 25, max: 100)
    pub limit: Option<usize>,
}

/// Safe read-only MCP server exposed by `get-hired mcp serve` over stdio.
#[derive(Clone)]
pub struct GetHiredMcpServer {
    backend: Arc<dyn McpWorkspaceBackend>,
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl GetHiredMcpServer {
    pub fn new(backend: Arc<dyn McpWorkspaceBackend>) -> Self {
        Self {
            backend,
            tool_router: Self::tool_router(),
        }
    }

    #[tool(
        description = "Return current get-hired workspace status, pipeline counts, outreach stats, and application metrics"
    )]
    async fn get_status(&self) -> Result<CallToolResult, McpError> {
        json_tool_result(self.backend.status_json().await)
    }

    #[tool(description = "List discovered/scored/researched job opportunities stored in SQLite")]
    async fn list_opportunities(
        &self,
        Parameters(args): Parameters<ListOpportunitiesArgs>,
    ) -> Result<CallToolResult, McpError> {
        let limit = args.limit.unwrap_or(20).clamp(1, 100);
        json_tool_result(self.backend.list_opportunities(args.stage, limit).await)
    }

    #[tool(description = "Search verified claims in the candidate Evidence Bank by keyword")]
    async fn search_evidence(
        &self,
        Parameters(args): Parameters<SearchEvidenceArgs>,
    ) -> Result<CallToolResult, McpError> {
        let limit = args.limit.unwrap_or(10).clamp(1, 50);
        json_tool_result(self.backend.search_evidence(args.query, limit).await)
    }

    #[tool(
        description = "List pending, approved, sent, or skipped outreach message drafts (read-only)"
    )]
    async fn list_drafts(
        &self,
        Parameters(args): Parameters<ListByStatusArgs>,
    ) -> Result<CallToolResult, McpError> {
        let limit = args.limit.unwrap_or(25).clamp(1, 100);
        json_tool_result(self.backend.list_drafts(args.status, limit).await)
    }

    #[tool(
        description = "List automated ATS applications and their screenshot/submission states (read-only)"
    )]
    async fn list_applications(
        &self,
        Parameters(args): Parameters<ListByStatusArgs>,
    ) -> Result<CallToolResult, McpError> {
        let limit = args.limit.unwrap_or(25).clamp(1, 100);
        json_tool_result(self.backend.list_applications(args.status, limit).await)
    }

    #[tool(description = "List reusable Q&A entries saved in the SQLite Answer Bank (read-only)")]
    async fn list_answer_bank(&self) -> Result<CallToolResult, McpError> {
        json_tool_result(self.backend.list_answer_bank().await)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for GetHiredMcpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_instructions(
            "get-hired read-only MCP server. Exposes workspace status, opportunities, verified candidate evidence, outreach drafts, ATS application states, and saved answers. All sending and application submissions remain strictly gated behind Telegram/CLI/TUI ApprovalGate.",
        )
    }
}

fn json_tool_result(res: anyhow::Result<Value>) -> Result<CallToolResult, McpError> {
    match res {
        Ok(val) => {
            let pretty = serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string());
            Ok(CallToolResult::success(vec![ContentBlock::text(pretty)]))
        }
        Err(e) => Ok(CallToolResult::error(vec![ContentBlock::text(
            e.to_string(),
        )])),
    }
}

/// Run [`GetHiredMcpServer`] on stdio (`stdin`/`stdout`) until EOF or client disconnect.
pub async fn serve_stdio(backend: Arc<dyn McpWorkspaceBackend>) -> anyhow::Result<()> {
    let server = GetHiredMcpServer::new(backend);
    let service = server.serve(rmcp::transport::stdio()).await?;
    let _ = service.waiting().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{PluginRegistry, PLUGIN_API_VERSION};

    struct MockBackend;

    #[async_trait]
    impl McpWorkspaceBackend for MockBackend {
        async fn status_json(&self) -> anyhow::Result<Value> {
            Ok(serde_json::json!({"dry_run": true, "opportunities": 3}))
        }

        async fn list_opportunities(
            &self,
            stage: Option<String>,
            limit: usize,
        ) -> anyhow::Result<Value> {
            Ok(serde_json::json!([
                {"company": "HyperionDB", "title": "Founding Rust Eng", "stage": stage.unwrap_or_else(|| "scored".into()), "limit": limit}
            ]))
        }

        async fn search_evidence(&self, query: String, limit: usize) -> anyhow::Result<Value> {
            Ok(serde_json::json!([
                {"claim": format!("Built Rust systems matching {}", query), "limit": limit}
            ]))
        }

        async fn list_drafts(
            &self,
            _status: Option<String>,
            _limit: usize,
        ) -> anyhow::Result<Value> {
            Ok(serde_json::json!([]))
        }

        async fn list_applications(
            &self,
            _status: Option<String>,
            _limit: usize,
        ) -> anyhow::Result<Value> {
            Ok(serde_json::json!([]))
        }

        async fn list_answer_bank(&self) -> anyhow::Result<Value> {
            Ok(serde_json::json!([{"question_pattern": "work authorization", "answer": "Yes"}]))
        }
    }

    #[tokio::test]
    async fn test_rmcp_server_client_and_tool_adapter_roundtrip() {
        assert_eq!(PLUGIN_API_VERSION, "0.1.0");

        let (server_io, client_io) = tokio::io::duplex(64 * 1024);
        let server = GetHiredMcpServer::new(Arc::new(MockBackend));

        let server_task = tokio::spawn(async move {
            let running = server.serve(server_io).await.unwrap();
            let _ = running.waiting().await;
        });

        let client = Arc::new(().serve(client_io).await.unwrap());
        let remote_tools = client.list_all_tools().await.unwrap();
        let names: Vec<String> = remote_tools.iter().map(|t| t.name.to_string()).collect();

        assert!(names.contains(&"get_status".to_string()));
        assert!(names.contains(&"list_opportunities".to_string()));
        assert!(names.contains(&"search_evidence".to_string()));
        // Safety invariant: no un-gated send or submit tools exposed
        assert!(!names
            .iter()
            .any(|n| n.contains("send") || n.contains("submit")));

        // Wrap remote MCP tool in PluginRegistry as ToolSafety::ReadOnly and execute via dyn Tool
        let mut reg = PluginRegistry::new();
        let search_remote = remote_tools
            .iter()
            .find(|t| t.name == "search_evidence")
            .unwrap();
        let adapter = Arc::new(McpToolAdapter::from_remote(
            "self",
            search_remote,
            client.clone(),
        ));
        reg.register_tool(
            adapter,
            ToolSafety::ReadOnly,
            PluginManifest::mcp_tool("self", "search_evidence", "Search evidence", true),
        );

        let ro_tools = reg.read_only_tools();
        assert_eq!(ro_tools.len(), 1);
        let res = ro_tools[0]
            .call(serde_json::json!({"query": "tokio", "limit": 5}))
            .await
            .unwrap();
        let first_claim = res[0]["claim"].as_str().unwrap().to_string();
        assert!(first_claim.contains("tokio"));

        drop(ro_tools);
        drop(reg);
        client.cancellation_token().cancel();
        if let Ok(owned) = Arc::try_unwrap(client) {
            let _ = owned.cancel().await;
        }
        let _ = tokio::time::timeout(std::time::Duration::from_secs(3), server_task).await;
    }
}
