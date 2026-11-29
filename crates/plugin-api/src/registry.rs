//! Frozen plugin registry, safety annotations, and API versioning for `get-hired`.
//!
//! External Rust plugins compile against `get-hired-plugin-api` directly (Phase 1
//! in-tree crates behind Cargo features — no unstable `.so` dynamic linking).

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use get_hired_core::traits::{Hook, Source, Tool, ToolSchema};

/// Semantic version of the frozen plugin API contract.
pub const PLUGIN_API_VERSION: &str = "0.1.0";

/// Monotonic integer protocol version bumped only on breaking trait/event changes.
pub const PLUGIN_PROTOCOL_VERSION: u32 = 1;

/// Safety classification for tools so read-only stages (e.g., Dossier Research)
/// can never invoke send/submit/mutating capabilities under prompt injection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolSafety {
    /// Safe for untrusted-content stages (HTML fetch, web search, local read).
    ReadOnly,
    /// Requires explicit human approval gate or gated caller context.
    Gated,
}

/// Extension slot implemented by a registered plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginKind {
    Source,
    Tool,
    Hook,
    Channel,
    McpServer,
}

/// Descriptive metadata manifest for a registered plugin or tool.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginManifest {
    pub name: String,
    pub version: String,
    pub api_version: String,
    pub kind: PluginKind,
    pub description: String,
    pub read_only: bool,
    pub transport: String,
}

impl PluginManifest {
    pub fn builtin(
        name: impl Into<String>,
        kind: PluginKind,
        description: impl Into<String>,
        read_only: bool,
    ) -> Self {
        Self {
            name: name.into(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            api_version: PLUGIN_API_VERSION.to_string(),
            kind,
            description: description.into(),
            read_only,
            transport: "in-process".to_string(),
        }
    }

    pub fn mcp_tool(
        server_name: &str,
        tool_name: &str,
        description: impl Into<String>,
        read_only: bool,
    ) -> Self {
        Self {
            name: format!("mcp:{}:{}", server_name, tool_name),
            version: PLUGIN_API_VERSION.to_string(),
            api_version: PLUGIN_API_VERSION.to_string(),
            kind: PluginKind::Tool,
            description: description.into(),
            read_only,
            transport: "mcp-stdio".to_string(),
        }
    }
}

/// Stored tool entry paired with its safety policy and manifest.
#[derive(Clone)]
pub struct RegisteredTool {
    pub tool: Arc<dyn Tool>,
    pub safety: ToolSafety,
    pub manifest: PluginManifest,
}

/// Summary counts exposed by [`PluginRegistry::stats`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PluginRegistryStats {
    pub sources: usize,
    pub tools_total: usize,
    pub tools_read_only: usize,
    pub hooks: usize,
    pub manifests: usize,
}

/// Unified in-process registry for `Source`, `Tool`, and `Hook` plugins (built-in or MCP-bridged).
#[derive(Default)]
pub struct PluginRegistry {
    sources: Vec<Arc<dyn Source>>,
    tools: HashMap<String, RegisteredTool>,
    tool_order: Vec<String>,
    hooks: Vec<Arc<dyn Hook>>,
    manifests: Vec<PluginManifest>,
}

impl PluginRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a discovery [`Source`] plugin.
    pub fn register_source(&mut self, source: Arc<dyn Source>, description: impl Into<String>) {
        self.manifests.push(PluginManifest::builtin(
            source.name(),
            PluginKind::Source,
            description,
            true,
        ));
        self.sources.push(source);
    }

    /// Register a [`Tool`] with an explicit [`ToolSafety`] classification.
    pub fn register_tool(
        &mut self,
        tool: Arc<dyn Tool>,
        safety: ToolSafety,
        manifest: PluginManifest,
    ) {
        let name = tool.name().to_string();
        if !self.tools.contains_key(&name) {
            self.tool_order.push(name.clone());
        }
        self.tools.insert(
            name,
            RegisteredTool {
                tool,
                safety,
                manifest: manifest.clone(),
            },
        );
        self.manifests.push(manifest);
    }

    /// Register a pipeline [`Hook`] plugin.
    pub fn register_hook(&mut self, hook: Arc<dyn Hook>, name: &str, description: &str) {
        self.manifests.push(PluginManifest::builtin(
            name,
            PluginKind::Hook,
            description,
            true,
        ));
        self.hooks.push(hook);
    }

    /// Record a manifest entry directly (e.g. for connected external servers or channels).
    pub fn add_manifest(&mut self, manifest: PluginManifest) {
        self.manifests.push(manifest);
    }

    pub fn sources(&self) -> &[Arc<dyn Source>] {
        &self.sources
    }

    pub fn hooks(&self) -> &[Arc<dyn Hook>] {
        &self.hooks
    }

    pub fn manifests(&self) -> &[PluginManifest] {
        &self.manifests
    }

    pub fn get_tool(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.get(name).map(|e| e.tool.clone())
    }

    /// Return all registered tools regardless of safety level.
    pub fn all_tools(&self) -> Vec<Arc<dyn Tool>> {
        self.tool_order
            .iter()
            .filter_map(|name| self.tools.get(name).map(|r| r.tool.clone()))
            .collect()
    }

    /// Return ONLY [`ToolSafety::ReadOnly`] tools, safe for untrusted research stages.
    pub fn read_only_tools(&self) -> Vec<Arc<dyn Tool>> {
        self.tool_order
            .iter()
            .filter_map(|name| {
                self.tools
                    .get(name)
                    .filter(|r| r.safety == ToolSafety::ReadOnly)
                    .map(|r| r.tool.clone())
            })
            .collect()
    }

    /// List tool schemas along with their safety tier.
    pub fn tool_schemas(&self) -> Vec<(ToolSchema, ToolSafety)> {
        self.tool_order
            .iter()
            .filter_map(|name| {
                self.tools
                    .get(name)
                    .map(|r| (r.tool.schema(), r.safety))
            })
            .collect()
    }

    pub fn stats(&self) -> PluginRegistryStats {
        let tools_read_only = self
            .tools
            .values()
            .filter(|r| r.safety == ToolSafety::ReadOnly)
            .count();
        PluginRegistryStats {
            sources: self.sources.len(),
            tools_total: self.tools.len(),
            tools_read_only,
            hooks: self.hooks.len(),
            manifests: self.manifests.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use serde_json::Value;

    struct DummyTool(&'static str);

    #[async_trait]
    impl Tool for DummyTool {
        fn name(&self) -> &str {
            self.0
        }

        fn schema(&self) -> ToolSchema {
            ToolSchema {
                name: self.0.to_string(),
                description: "test".to_string(),
                parameters: serde_json::json!({"type": "object"}),
            }
        }

        async fn call(&self, _args: Value) -> anyhow::Result<Value> {
            Ok(serde_json::json!({"ok": true}))
        }
    }

    #[test]
    fn test_plugin_registry_filters_read_only_tools() {
        assert_eq!(PLUGIN_PROTOCOL_VERSION, 1);
        let mut reg = PluginRegistry::new();
        reg.register_tool(
            Arc::new(DummyTool("fetch_docs")),
            ToolSafety::ReadOnly,
            PluginManifest::builtin("fetch_docs", PluginKind::Tool, "Read docs", true),
        );
        reg.register_tool(
            Arc::new(DummyTool("mutate_external")),
            ToolSafety::Gated,
            PluginManifest::builtin("mutate_external", PluginKind::Tool, "Gated tool", false),
        );

        assert_eq!(reg.all_tools().len(), 2);
        let ro = reg.read_only_tools();
        assert_eq!(ro.len(), 1);
        assert_eq!(ro[0].name(), "fetch_docs");
        assert_eq!(reg.stats().tools_read_only, 1);
    }
}
