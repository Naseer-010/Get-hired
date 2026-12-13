//! Shared MCP commands for the native CLI and chat.
use std::{path::Path, sync::Arc};

use anyhow::{Context, Result};
use clap::Parser;
use get_hired_core::Tool;
use get_hired_pipeline::DatabaseMcpBackend;
use get_hired_plugin_api::{serve_stdio, McpClientManager, McpServerSpec, PluginRegistry};
use get_hired_store::Database;

use crate::{config::AppConfig, McpAction};

#[derive(Parser)]
#[command(name = "/mcp")]
struct ChatArgs {
    #[command(subcommand)]
    action: McpAction,
}

pub fn parse_chat(arguments: &str) -> Result<Option<McpAction>> {
    let words = shlex::split(arguments).context("Unclosed quote in MCP arguments")?;
    match ChatArgs::try_parse_from(std::iter::once("/mcp").chain(words.iter().map(String::as_str)))
    {
        Ok(args) => Ok(Some(args.action)),
        Err(error) if error.kind() == clap::error::ErrorKind::DisplayHelp => {
            print!("{error}");
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

/// Model Context Protocol (MCP) client configuration and stdio server commands.
pub async fn run(action: McpAction, path: &Path, config: &mut AppConfig) -> Result<()> {
    match action {
        McpAction::List => {
            println!("\nMCP Integrations (enabled={}):\n", config.mcp.enabled);
            if config.mcp.servers.is_empty() {
                println!("  No external MCP servers configured.");
            } else {
                for s in &config.mcp.servers {
                    let tier = if s.read_only { "read-only" } else { "gated" };
                    println!(
                        "  {}  {}  {tier}",
                        s.name,
                        if s.enabled { "enabled" } else { "disabled" }
                    );
                }
            }
            Ok(())
        }
        McpAction::Add {
            name,
            command,
            args,
            gated,
        } => {
            anyhow::ensure!(
                !name.trim().is_empty() && !command.trim().is_empty(),
                "Enter a server name and command"
            );
            let mut next = config.clone();
            next.mcp.servers.retain(|s| s.name != name);
            next.mcp.servers.push(McpServerSpec {
                name: name.clone(),
                command,
                args,
                read_only: !gated,
                enabled: true,
                ..Default::default()
            });
            next.mcp.enabled = true;
            crate::settings::persist(config, next, path, None)?;
            println!(
                "Saved MCP server '{}' (read_only={}) to {}",
                name,
                !gated,
                path.display()
            );
            Ok(())
        }
        McpAction::Remove { name } => {
            let mut next = config.clone();
            let before = next.mcp.servers.len();
            next.mcp.servers.retain(|s| s.name != name);
            if next.mcp.servers.len() == before {
                anyhow::bail!("No MCP server named '{}'", name);
            }
            crate::settings::persist(config, next, path, None)?;
            println!("Removed MCP server '{}' from {}", name, path.display());
            Ok(())
        }
        McpAction::Test { name } => {
            let targets: Vec<&McpServerSpec> = config
                .mcp
                .servers
                .iter()
                .filter(|s| match name.as_deref() {
                    Some(target) => s.name == target,
                    None => s.enabled,
                })
                .collect();

            if targets.is_empty() {
                anyhow::bail!(
                    "No matching enabled MCP server(s) configured. Add one with `get-hired mcp add`."
                );
            }

            let mgr = McpClientManager::new();
            let mut reg = PluginRegistry::new();
            for spec in targets {
                println!("Connecting MCP server '{}'...", spec.name);
                let tools = mgr.connect_server(spec, Some(&mut reg)).await?;
                println!("  OK! Discovered {} tool(s):", tools.len());
                for t in tools {
                    println!("    - {} ({})", t.remote_name(), t.schema().description);
                }
            }
            let stats = reg.stats();
            println!(
                "\nTotal registered MCP tools: {} (read-only={})",
                stats.tools_total, stats.tools_read_only
            );
            Ok(())
        }
        McpAction::Serve => {
            let db = Database::new(&config.database_path).await?;
            let backend = Arc::new(DatabaseMcpBackend::new(db.clone(), config.dry_run));
            serve_stdio(backend).await?;
            db.close().await;
            Ok(())
        }
    }
}
