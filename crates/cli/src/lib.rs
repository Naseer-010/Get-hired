//! get-hired CLI - clap command definitions and routing.

pub mod config;
pub mod profile;
pub mod tui;

use clap::{Parser, Subcommand};

/// get-hired: An agentic job search harness.
///
/// Discovers startups, YC companies, and job opportunities,
/// researches them, drafts personalized outreach, and manages
/// the entire application pipeline — controlled via CLI/TUI and Telegram.
#[derive(Parser, Debug)]
#[command(name = "get-hired", version, about, long_about = None)]
#[command(propagate_version = true)]
pub struct Cli {
    /// Path to config file
    #[arg(short, long, global = true, env = "GET_HIRED_CONFIG")]
    pub config: Option<String>,

    /// Log level (trace, debug, info, warn, error)
    #[arg(short, long, global = true, default_value = "info")]
    pub log_level: String,

    /// Force dry-run mode (no real sending/applying)
    #[arg(long, global = true)]
    pub dry_run: bool,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Initialize a new get-hired workspace
    Init {
        /// Directory to initialize in (default: current directory / XDG defaults)
        #[arg(default_value = ".")]
        path: String,
    },

    /// Manage your profile and evidence bank
    Profile {
        #[command(subcommand)]
        action: ProfileAction,
    },

    /// Start the agent server (pipeline + Telegram + scheduler)
    Serve {
        /// Run in foreground
        #[arg(long)]
        foreground: bool,
    },

    /// Run the pipeline once (discover -> score -> research -> draft)
    Run {
        /// Only run specific stages
        #[arg(long)]
        stages: Option<Vec<String>>,
        /// Maximum opportunities to process
        #[arg(long, default_value = "20")]
        limit: usize,
    },

    /// Show current status and statistics
    Status,

    /// Launch the interactive TUI dashboard
    Tui,

    /// Manage LLM provider configuration and BYO API keys
    Llm {
        #[command(subcommand)]
        action: LlmAction,
    },

    /// Manage Telegram bot connection
    Telegram {
        #[command(subcommand)]
        action: TelegramAction,
    },

    /// Generate or view the config file
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },

    /// Export data (opportunities, evidence, audit, profile, all)
    Export {
        /// What to export: opportunities, evidence, audit, profile, all
        #[arg(default_value = "all")]
        what: String,
        /// Output format: json, csv
        #[arg(long, default_value = "json")]
        format: String,
        /// Output file path (default: stdout)
        #[arg(short, long)]
        output: Option<String>,
    },

    /// Show the audit log
    Audit {
        /// Number of recent entries to show
        #[arg(long, default_value = "50")]
        limit: i64,
        /// Filter by event kind
        #[arg(long)]
        kind: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum ProfileAction {
    /// Ingest a profile from a JSON, TOML, Markdown, or text file
    Ingest {
        /// Path to the profile or resume file
        path: String,
        /// Use the offline faux LLM provider for Markdown/text parsing & embeddings
        #[arg(long)]
        faux: bool,
        /// Skip generating embeddings for evidence entries
        #[arg(long)]
        no_embed: bool,
    },
    /// Show the current profile
    Show,
    /// Generate a sample profile template
    Template {
        /// Output path (default: stdout)
        #[arg(short, long)]
        output: Option<String>,
    },
    /// Show evidence bank entries
    Evidence {
        /// Search query
        #[arg(short, long)]
        query: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum LlmAction {
    /// Test connection to configured LLM providers
    Test {
        /// Only run deterministic faux provider checks (offline)
        #[arg(long)]
        faux: bool,
    },
    /// Show current LLM configuration
    Show,
    /// Configure a provider and persist its BYO API key to config.toml
    SetKey {
        /// Provider: openai, openrouter, anthropic, gemini, ollama, faux
        provider: String,
        /// API key value (pass "" for local ollama)
        key: String,
        /// Which model role to configure: scoring, drafting, embedding, all
        #[arg(long, default_value = "all")]
        role: String,
        /// Override model name
        #[arg(long)]
        model: Option<String>,
        /// Override base URL (for OpenAI-compatible endpoints)
        #[arg(long)]
        base_url: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum TelegramAction {
    /// Set up and save the Telegram bot token (and optional chat_id) to config.toml
    Setup {
        /// Bot token from @BotFather
        token: String,
        /// Optional Telegram chat ID
        #[arg(long)]
        chat_id: Option<i64>,
    },
    /// Test the Telegram bot connection via Bot API getMe
    Test,
    /// Show current Telegram configuration
    Show,
}

#[derive(Subcommand, Debug)]
pub enum ConfigAction {
    /// Generate a default config file
    Generate {
        /// Output path
        #[arg(short, long)]
        output: Option<String>,
    },
    /// Show current resolved configuration
    Show,
    /// Show the resolved config file path
    Path,
}
