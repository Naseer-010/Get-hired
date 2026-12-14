//! get-hired CLI - clap command definitions and routing.

pub mod chat;
mod chat_tools;
pub mod config;
pub mod doctor;
pub mod link;
pub mod mcp_command;
pub mod monitoring;
pub mod profile;
pub mod runtime;
pub mod service;
pub mod settings;
mod terminal_ui;
pub mod tui;

use clap::{Parser, Subcommand};

/// get-hired: An agentic job search harness.
///
/// Discovers startups, YC companies, and job opportunities,
/// researches them, drafts grounded outreach, routes approvals via Telegram,
/// sends via Gmail OAuth2, and tracks replies & follow-ups.
#[derive(Parser, Debug)]
#[command(name = "get-hired", version, about, long_about = None)]
#[command(propagate_version = true)]
pub struct Cli {
    /// Path to config file
    #[arg(short, long, global = true, env = "GET_HIRED_CONFIG")]
    pub config: Option<String>,

    /// Log level (trace, debug, info, warn, error)
    #[arg(short, long, global = true)]
    pub log_level: Option<String>,

    /// Force dry-run mode (no real sending/applying)
    #[arg(long, global = true)]
    pub dry_run: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Guided setup for profile, models, sources, schedule, safety and integrations.
    Setup { section: Option<String> },
    /// Inspect or edit persistent, type-checked settings.
    Settings {
        #[command(subcommand)]
        action: Option<SettingsAction>,
    },
    /// Choose a model interactively, or set one for a role.
    Model {
        role: Option<String>,
        model: Option<String>,
    },
    /// Link a notification integration (currently Telegram).
    Link {
        #[arg(default_value = "telegram")]
        service: String,
        #[arg(long)]
        chat_id: Option<i64>,
    },
    /// Unlink a notification integration.
    Unlink {
        #[arg(default_value = "telegram")]
        service: String,
    },
    /// Poll configured GitHub and resume monitors once (no outbound actions).
    Monitor,
    /// Validate local setup; optionally probe real models using mock outbound actions.
    Doctor {
        #[arg(long)]
        probe_models: bool,
    },
    /// Inspect uncertain outbound deliveries and reconcile them after checking Gmail.
    Actions {
        #[command(subcommand)]
        action: ActionsAction,
    },
    /// Show stored career suggestions triggered by monitoring and learning.
    Suggestions,
    /// Inspect/reset learned signals, or explicitly prefer/avoid an opportunity.
    Feedback {
        opportunity_id: Option<String>,
        /// prefer or avoid
        choice: Option<String>,
        #[arg(long, conflicts_with = "opportunity_id")]
        reset: bool,
    },
    /// Initialize a new get-hired workspace
    Init {
        /// Directory to initialize in (default: current directory / XDG defaults)
        #[arg(default_value = ".")]
        path: String,
        /// Omit next-step instructions for the bundled launcher.
        #[arg(long)]
        quiet: bool,
    },

    /// Manage your profile and evidence bank
    Profile {
        #[command(subcommand)]
        action: ProfileAction,
    },

    /// Manage discovery sources (YC, HN, Greenhouse, Lever, Ashby, Workable, RSS)
    Sources {
        #[command(subcommand)]
        action: SourcesAction,
    },

    /// Start the agent server (cron scheduler + Telegram bot + pipeline)
    Serve {
        /// Run in foreground
        #[arg(long)]
        foreground: bool,
        #[arg(long, hide = true)]
        console_managed: bool,
        /// Use offline faux sources and faux LLM (for safe testing)
        #[arg(long)]
        faux: bool,
    },

    /// Run the pipeline once (discover -> score -> research -> draft -> apply -> track -> digest)
    Run {
        /// Specific comma-separated stages: discover,score,research,draft,apply,track,digest
        #[arg(long, value_delimiter = ',')]
        stages: Option<Vec<String>>,
        /// Maximum opportunities to fetch/process per stage
        #[arg(long, default_value = "25")]
        limit: usize,
        /// Use offline FauxSource, FauxProvider, MockEmailSender, and MockBrowserDriver
        #[arg(long)]
        faux: bool,
        /// Deliver Telegram digest at the end of the run
        #[arg(long)]
        send_digest: bool,
        /// Optional keyword filters passed to sources
        #[arg(long)]
        filter: Vec<String>,
    },

    /// Inspect, approve, edit, or skip outreach drafts
    Drafts {
        #[command(subcommand)]
        action: DraftsAction,
    },

    /// Inspect, approve, skip, or complete automated ATS applications
    Apply {
        #[command(subcommand)]
        action: ApplyAction,
    },

    /// Manage reusable application answers in the local answer bank
    Answers {
        #[command(subcommand)]
        action: AnswersAction,
    },

    /// Configure and authorize Gmail OAuth2 for sending & reply tracking
    Gmail {
        #[command(subcommand)]
        action: GmailAction,
    },

    /// Show current status and statistics
    Status,

    /// Open the interactive career chat
    Tui {
        /// Use offline faux sources and faux LLM (for safe testing)
        #[arg(long)]
        faux: bool,
    },
    /// Open the opportunities, profile and review dashboard
    Dashboard {
        /// Use offline models and simulated review actions
        #[arg(long)]
        faux: bool,
    },

    /// Launch interactive chat REPL (like opencode) with /slash commands and LLM prompting
    #[command(alias = "console")]
    Chat {
        /// Use offline faux LLM provider (for safe testing without API keys)
        #[arg(long)]
        faux: bool,
    },

    /// Manage LLM provider configuration and BYO API keys
    Llm {
        #[command(subcommand)]
        action: LlmAction,
    },

    /// Manage Telegram bot connection and digest delivery
    Telegram {
        #[command(subcommand)]
        action: TelegramAction,
    },

    /// Manage Model Context Protocol (MCP) client servers and expose read-only stdio MCP server
    Mcp {
        #[command(subcommand)]
        action: McpAction,
    },

    /// Show frozen Plugin API version and registered Source/Hook/Tool manifests
    Plugins,

    /// Generate or view the config file
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },

    /// Export data (opportunities, drafts, applications, answers, evidence, audit, profile, all)
    Export {
        /// What to export: opportunities, drafts, applications, answers, evidence, audit, profile, all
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
pub enum SettingsAction {
    Show,
    Get { key: String },
    Set { key: String, value: String },
}

#[derive(Subcommand, Debug)]
pub enum ActionsAction {
    List,
    /// Clear an uncertain intent only after checking that Gmail did not send it.
    Retry {
        id: String,
        #[arg(long, required = true)]
        confirmed_not_sent: bool,
    },
    /// Attach the IDs of a Gmail message that was actually delivered.
    Reconcile {
        id: String,
        #[arg(long)]
        message_id: String,
        #[arg(long)]
        thread_id: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum McpAction {
    /// List configured external MCP tool servers
    List,
    /// Register an external MCP stdio server in config.toml
    Add {
        /// Unique server name (e.g. github, fetch, brave)
        name: String,
        /// Executable command (e.g. npx, uvx, python3)
        command: String,
        /// Arguments passed to the command (e.g. `--arg -y --arg @modelcontextprotocol/server-fetch`)
        #[arg(long = "arg", allow_hyphen_values = true)]
        args: Vec<String>,
        /// Allow non-read-only external tools (excluded from untrusted dossier research)
        #[arg(long)]
        gated: bool,
    },
    /// Remove a configured MCP server from config.toml
    Remove {
        /// Server name to remove
        name: String,
    },
    /// Connect to configured MCP server(s) via rmcp and list discovered tool schemas
    Test {
        /// Optional server name (tests all enabled servers if omitted)
        name: Option<String>,
    },
    /// Run get-hired's safe read-only MCP server over stdio (for Claude Desktop / Cursor / Antigravity)
    Serve,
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
    /// Show dated profile snapshots
    History,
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
pub enum SourcesAction {
    /// List configured discovery sources and ATS boards
    List,
    /// Add an ATS board, YC batch, RSS feed, or keyword filter
    Add {
        /// Kind: greenhouse, lever, ashby, workable, rss, yc-batch, keyword
        kind: String,
        /// Board slug, feed URL, batch (e.g. W25), or keyword
        value: String,
    },
    /// Remove an ATS board, YC batch, RSS feed, or keyword filter
    Remove {
        /// Kind: greenhouse, lever, ashby, workable, rss, yc-batch, keyword
        kind: String,
        /// Value to remove
        value: String,
    },
    /// Enable or disable a built-in source (yc, hn)
    Toggle {
        /// Source: yc, hn
        source: String,
        /// Enable (`true`) or disable (`false`)
        enabled: bool,
    },
    /// Fetch and preview live items from a source without saving to DB
    Test {
        /// Source: yc, hn, greenhouse, lever, ashby, workable, rss, faux
        source: String,
        /// Maximum items to display
        #[arg(long, default_value = "5")]
        limit: usize,
        /// Optional keyword filter
        #[arg(long)]
        filter: Vec<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum DraftsAction {
    /// List drafts (optionally filtered by status: pending_approval, sent, skipped)
    List {
        #[arg(long)]
        status: Option<String>,
    },
    /// Show full details of a single draft
    Show {
        /// Draft ID (full UUID or unique prefix)
        id: String,
    },
    /// Approve and send a pending draft via ApprovalGate
    Approve {
        /// Draft ID (full UUID or unique prefix)
        id: String,
        /// Use MockEmailSender instead of live Gmail API
        #[arg(long)]
        faux: bool,
    },
    /// Replace a draft's message body
    Edit {
        /// Draft ID (full UUID or unique prefix)
        id: String,
        /// Updated message body
        body: String,
    },
    /// Replace a pending draft using the current profile, with fresh evidence and a new approval.
    Regenerate { id: String },
    /// Export a social DM and recipient for manual platform delivery.
    Handoff { id: String },
    /// Record a manual DM delivery with a receipt URL or operator note.
    Complete {
        id: String,
        #[arg(long)]
        receipt: String,
    },
    /// Skip a pending draft
    Skip {
        /// Draft ID (full UUID or unique prefix)
        id: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum ApplyAction {
    /// List automated ATS applications (optionally filtered by status: pending_approval, filling, approved, submitted, failed, skipped)
    List {
        #[arg(long)]
        status: Option<String>,
    },
    /// Show full details, filled fields, and screenshot path of an application
    Show {
        /// Application ID (full UUID or unique prefix)
        id: String,
    },
    /// Approve and submit a filled application via ApprovalGate
    Approve {
        /// Application ID (full UUID or unique prefix)
        id: String,
        /// Use MockBrowserDriver instead of Playwright headless Chromium
        #[arg(long)]
        faux: bool,
    },
    /// Refill an application after new answers or form changes (requires a new review).
    Prepare {
        id: String,
        #[arg(long)]
        faux: bool,
    },
    /// Skip a pending application
    Skip {
        /// Application ID (full UUID or unique prefix)
        id: String,
    },
    /// Mark a CAPTCHA-paused application as manually completed/submitted
    Complete {
        /// Application ID (full UUID or unique prefix)
        id: String,
        #[arg(long)]
        receipt: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum AnswersAction {
    /// List saved entries in the local answer bank
    List,
    /// Save or update a question pattern -> answer entry
    Add {
        /// Question pattern or label (e.g. "work authorization", "salary")
        pattern: String,
        /// Reusable answer text
        answer: String,
        /// Mark as sensitive (always prompt if not previously saved)
        #[arg(long)]
        sensitive: bool,
    },
    /// Test matching a question string against the answer bank
    Match {
        /// Question label to test
        question: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum GmailAction {
    /// Save Google OAuth2 client credentials and sender email to config.toml
    Setup {
        #[arg(long)]
        client_id: String,
        #[arg(long)]
        client_secret: String,
        #[arg(long)]
        sender_email: String,
    },
    /// Run interactive local OAuth2 loopback authorization and save refresh_token
    Auth,
    /// Verify Gmail API connection by calling users/me/profile
    Test,
    /// Show current Gmail OAuth2 configuration (secrets masked)
    Show,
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
    /// Test the Telegram bot connection via Bot API getMe (and optionally send a test message)
    Test {
        /// Send a verification message to the configured chat_id
        #[arg(long)]
        send_sample: bool,
    },
    /// Send the daily digest immediately to Telegram (or preview in stdout if --preview)
    Digest {
        /// Print formatted digest cards locally without calling Telegram API
        #[arg(long)]
        preview: bool,
        /// Maximum opportunities in digest
        #[arg(long, default_value = "10")]
        limit: usize,
    },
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
    /// Toggle dry-run mode in config.toml (`true` = safe simulated sends, `false` = live)
    SetDryRun {
        #[arg(action = clap::ArgAction::Set)]
        enabled: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tui_faux_flag_parsing() {
        let default_cli = Cli::try_parse_from(["get-hired", "tui"]).unwrap();
        assert!(matches!(
            default_cli.command,
            Some(Commands::Tui { faux: false })
        ));

        let faux_cli = Cli::try_parse_from(["get-hired", "tui", "--faux"]).unwrap();
        assert!(matches!(
            faux_cli.command,
            Some(Commands::Tui { faux: true })
        ));
    }
}
