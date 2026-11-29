//! `get-hired-plugin-api` — Frozen public extension API and MCP support.
//!
//! External Rust plugins build against the re-exported [`Source`], [`Tool`],
//! [`Hook`], and [`Channel`] traits plus core domain types and [`PluginRegistry`],
//! pinned to [`PLUGIN_API_VERSION`] / [`PLUGIN_PROTOCOL_VERSION`].
//!
//! Avoids dynamic `.so` loading (unstable Rust ABI) in favor of Phase-1 in-tree
//! Cargo crates and Model Context Protocol (`mcp` feature via `rmcp`).

pub mod registry;

#[cfg(feature = "mcp")]
pub mod mcp;

pub use registry::{
    PluginKind, PluginManifest, PluginRegistry, PluginRegistryStats, RegisteredTool, ToolSafety,
    PLUGIN_API_VERSION, PLUGIN_PROTOCOL_VERSION,
};

#[cfg(feature = "mcp")]
pub use mcp::{
    serve_stdio, GetHiredMcpServer, ListByStatusArgs, ListOpportunitiesArgs, McpClientManager,
    McpServerSpec, McpToolAdapter, McpWorkspaceBackend, SearchEvidenceArgs,
};

// Re-export the four frozen extension traits & companion types from core.
pub use get_hired_core::traits::{
    Channel, Hook, HookAction, Inbound, InboundKind, InlineButton, Outbound, OutboundKind, Source,
    SourceContext, Tool, ToolSchema,
};

// Re-export stable domain, event, and profile/evidence contracts for plugins.
pub use get_hired_core::events::{EventKind, PipelineEvent};
pub use get_hired_core::evidence::{Evidence, EvidenceBank, EvidenceCategory};
pub use get_hired_core::profile::UserProfile;
pub use get_hired_core::types::{
    Application, ApplicationStatus, Contact, Dossier, Draft, DraftStatus, Id, MessageChannel,
    Opportunity, OpportunityStage, SourceKind,
};
