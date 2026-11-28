//! get-hired CLI entry point.
//!
//! Routes CLI commands to their handlers and manages the application lifecycle.

use std::io::IsTerminal;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Parser;
use serde::Deserialize;
use tracing::{info, warn};
use tracing_subscriber::{fmt, EnvFilter};

use get_hired_cli::config::{mask_secret, AppConfig};
use get_hired_cli::{
    profile, tui, Cli, Commands, ConfigAction, LlmAction, ProfileAction, TelegramAction,
};
use get_hired_llm::config::LlmConfig;
use get_hired_llm::faux::FauxProvider;
use get_hired_llm::provider::{ChatMessage, CompletionRequest, EmbeddingRequest, LlmProvider};
use get_hired_llm::build_provider;
use get_hired_store::repos::{AuditRepo, EvidenceRepo, OpportunityRepo, ProfileRepo};
use get_hired_store::Database;

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(&cli.log_level));

    fmt()
        .with_env_filter(filter)
        .with_target(false)
        .compact()
        .init();

    let mut config = AppConfig::load(cli.config.as_deref())
        .context("Failed to load configuration")?;
    config.apply_cli_overrides(cli.dry_run);

    info!("get-hired v{}", env!("CARGO_PKG_VERSION"));

    let cfg_path = cli.config.as_deref();

    match cli.command {
        Commands::Init { path } => cmd_init(&path, cfg_path, &config).await,
        Commands::Profile { action } => cmd_profile(action, &config).await,
        Commands::Serve { foreground } => cmd_serve(foreground, &config).await,
        Commands::Run { stages, limit } => cmd_run(stages, limit, &config).await,
        Commands::Status => cmd_status(&config).await,
        Commands::Tui => cmd_tui(&config).await,
        Commands::Llm { action } => cmd_llm(action, cfg_path, &mut config).await,
        Commands::Telegram { action } => cmd_telegram(action, cfg_path, &mut config).await,
        Commands::Config { action } => cmd_config(action, cfg_path, &config),
        Commands::Export {
            what,
            format,
            output,
        } => cmd_export(&what, &format, output.as_deref(), &config).await,
        Commands::Audit { limit, kind } => cmd_audit(limit, kind.as_deref(), &config).await,
    }
}

/// Initialize a new get-hired workspace.
async fn cmd_init(path: &str, cli_cfg: Option<&str>, config: &AppConfig) -> Result<()> {
    let mut cfg = config.clone();
    let config_path = if path == "." {
        AppConfig::resolve_config_path(cli_cfg)
    } else {
        let base = PathBuf::from(path);
        let data = base.join("data");
        cfg.data_dir = data.to_string_lossy().to_string();
        cfg.database_path = data.join("get-hired.db").to_string_lossy().to_string();
        cli_cfg
            .map(PathBuf::from)
            .unwrap_or_else(|| base.join("config.toml"))
    };

    std::fs::create_dir_all(&cfg.data_dir)
        .with_context(|| format!("Failed to create data directory: {}", cfg.data_dir))?;

    if !config_path.exists() {
        cfg.save(Some(&config_path.to_string_lossy()))?;
        info!("Created config file at {}", config_path.display());
    } else {
        info!("Config file already exists at {}", config_path.display());
    }

    let db = Database::new(&cfg.database_path).await?;
    info!("Initialized database at {}", cfg.database_path);
    db.close().await;

    let profile_path = PathBuf::from(&cfg.data_dir).join("profile.json");
    if !profile_path.exists() {
        let sample = profile::generate_sample_profile();
        std::fs::write(&profile_path, &sample)?;
        info!("Created sample profile at {}", profile_path.display());
    }

    println!("\nget-hired workspace initialized!");
    println!("\nNext steps:");
    println!("  1. Edit your profile:   {}", profile_path.display());
    println!("  2. Edit config:         {}", config_path.display());
    println!("  3. Set BYO API key:     get-hired llm set-key openai <YOUR_KEY>");
    println!(
        "  4. Ingest profile:      get-hired profile ingest {}",
        profile_path.display()
    );
    println!("  5. Open TUI dashboard:  get-hired tui");
    println!("  6. Start agent server:  get-hired serve --foreground");

    Ok(())
}

/// Profile management commands.
async fn cmd_profile(action: ProfileAction, config: &AppConfig) -> Result<()> {
    match action {
        ProfileAction::Ingest {
            path,
            faux,
            no_embed,
        } => {
            let db = Database::new(&config.database_path).await?;
            let owned_parser: Option<std::sync::Arc<dyn LlmProvider>> = if faux {
                Some(std::sync::Arc::new(FauxProvider::new()))
            } else {
                build_provider(&config.drafting_llm).ok()
            };

            let owned_embed: Option<std::sync::Arc<dyn LlmProvider>> = if no_embed {
                None
            } else if faux {
                Some(std::sync::Arc::new(FauxProvider::new()))
            } else {
                build_provider(&config.embedding_llm).ok()
            };

            let profile = profile::ingest_profile(
                &path,
                &db,
                owned_parser.as_deref(),
                owned_embed.as_deref(),
            )
            .await?;

            println!("\nProfile ingested successfully!");
            println!("   Name:      {}", profile.name);
            println!("   Email:     {}", profile.email);
            println!("   Skills:    {}", profile.skills.join(", "));
            println!(
                "   Evidence:  {} entries in bank",
                profile.evidence_bank.entries.len()
            );

            db.close().await;
            Ok(())
        }
        ProfileAction::Show => {
            let db = Database::new(&config.database_path).await?;
            match ProfileRepo::load(db.pool()).await? {
                Some(profile) => {
                    println!("\nProfile: {}", profile.name);
                    println!("   Email:      {}", profile.email);
                    if let Some(ref loc) = profile.location {
                        println!("   Location:   {}", loc);
                    }
                    if let Some(ref headline) = profile.headline {
                        println!("   Headline:   {}", headline);
                    }
                    println!("   Skills:     {}", profile.skills.join(", "));
                    println!("   Experience: {} positions", profile.experiences.len());
                    println!("   Projects:   {} projects", profile.projects.len());
                    println!(
                        "   Evidence:   {} entries",
                        profile.evidence_bank.entries.len()
                    );
                    println!("\n   Preferences:");
                    println!("     Roles:     {}", profile.preferences.roles.join(", "));
                    println!(
                        "     Locations: {}",
                        profile.preferences.locations.join(", ")
                    );
                    println!(
                        "     Remote:    {}",
                        if profile.preferences.remote_only {
                            "only"
                        } else {
                            "open to both"
                        }
                    );
                }
                None => {
                    println!("No profile found. Run: get-hired profile ingest <file>");
                }
            }

            db.close().await;
            Ok(())
        }
        ProfileAction::Template { output } => {
            let template = profile::generate_sample_profile();
            match output {
                Some(path) => {
                    std::fs::write(&path, &template)?;
                    println!("Sample profile written to {}", path);
                }
                None => {
                    println!("{}", template);
                }
            }
            Ok(())
        }
        ProfileAction::Evidence { query } => {
            let db = Database::new(&config.database_path).await?;
            let entries = match query {
                Some(q) => EvidenceRepo::search(db.pool(), &q).await?,
                None => EvidenceRepo::all(db.pool()).await?,
            };

            if entries.is_empty() {
                println!("No evidence entries found.");
            } else {
                println!("\nEvidence Bank ({} entries):\n", entries.len());
                for entry in &entries {
                    let emb_tag = if entry.embedding.is_some() {
                        " [emb]"
                    } else {
                        ""
                    };
                    println!("  [{:11}]{} {}", entry.category, emb_tag, entry.claim);
                    if let Some(ref details) = entry.details {
                        println!("               {}", details);
                    }
                }
            }

            db.close().await;
            Ok(())
        }
    }
}

/// Start the agent server.
async fn cmd_serve(foreground: bool, config: &AppConfig) -> Result<()> {
    if !foreground {
        warn!("Daemon mode not yet implemented. Running in foreground.");
    }

    println!("Starting get-hired agent server...");
    println!("   Database:  {}", config.database_path);
    println!("   Dry-run:   {}", config.dry_run);
    println!(
        "   Telegram:  {}",
        if config.telegram.enabled {
            "configured"
        } else {
            "disabled"
        }
    );

    let _db = Database::new(&config.database_path).await?;

    println!("\nPipeline engine and Telegram digest loop will be wired in Goal 2.");
    println!("   Press Ctrl+C to stop.\n");

    tokio::signal::ctrl_c().await?;
    println!("\nAgent server stopped.");

    Ok(())
}

/// Run the pipeline once.
async fn cmd_run(_stages: Option<Vec<String>>, _limit: usize, config: &AppConfig) -> Result<()> {
    let _db = Database::new(&config.database_path).await?;
    println!("Pipeline execution will be implemented in Goal 2 (Sources, Scoring & Dossier).");
    Ok(())
}

/// Show current status.
async fn cmd_status(config: &AppConfig) -> Result<()> {
    let db = Database::new(&config.database_path).await?;
    let recent = OpportunityRepo::recent(db.pool(), 5).await?;
    let audit = AuditRepo::recent(db.pool(), 5).await?;
    let evidence_count = EvidenceRepo::all(db.pool()).await?.len();
    let profile = ProfileRepo::load(db.pool()).await?;

    println!("\nget-hired Status\n");
    println!("   Database:      {}", config.database_path);
    println!("   Dry-run:       {}", config.dry_run);
    println!(
        "   Profile:       {}",
        profile
            .as_ref()
            .map(|p| p.name.as_str())
            .unwrap_or("(none)")
    );
    println!("   Evidence bank: {} entries", evidence_count);
    println!(
        "   Telegram:      {}",
        if config.telegram.enabled {
            "enabled"
        } else {
            "disabled"
        }
    );

    if recent.is_empty() {
        println!("\n   No opportunities discovered yet.");
    } else {
        println!("\n   Recent opportunities:");
        for opp in &recent {
            println!(
                "     * [{}] {} at {} ({})",
                opp.stage, opp.title, opp.company, opp.source
            );
        }
    }

    if !audit.is_empty() {
        println!("\n   Recent audit log:");
        for entry in &audit {
            println!(
                "     * [{}] {} ({})",
                entry.event_kind,
                entry.opportunity_id.as_deref().unwrap_or("-"),
                entry.created_at
            );
        }
    }

    db.close().await;
    Ok(())
}

/// Launch TUI dashboard.
async fn cmd_tui(config: &AppConfig) -> Result<()> {
    if !std::io::stdout().is_terminal() {
        anyhow::bail!("`get-hired tui` requires an interactive terminal (TTY).");
    }
    let db = Database::new(&config.database_path).await?;
    let result = tui::run_tui(config, &db).await;
    db.close().await;
    result
}

/// LLM management commands.
async fn cmd_llm(
    action: LlmAction,
    cli_cfg: Option<&str>,
    config: &mut AppConfig,
) -> Result<()> {
    match action {
        LlmAction::Test { faux: faux_only } => {
            println!("Testing LLM providers...\n");

            let faux = FauxProvider::new();
            faux.health_check().await?;
            println!("  [OK] faux provider health check");

            let scoring_req = CompletionRequest::new(vec![
                ChatMessage::system("Score opportunity as JSON."),
                ChatMessage::user("Rust startup"),
            ]);
            faux.queue_response(FauxProvider::default_scoring_response());
            let faux_resp = faux.complete(scoring_req).await?;
            println!(
                "  [OK] faux completion ({} tokens): {}",
                faux_resp.usage.total_tokens, faux_resp.content
            );

            let emb_resp = faux
                .embed(EmbeddingRequest {
                    texts: vec!["Rust distributed systems".to_string()],
                    model: None,
                })
                .await?;
            println!(
                "  [OK] faux embeddings: dim={}",
                emb_resp.embeddings[0].len()
            );

            if faux_only {
                return Ok(());
            }

            println!("\nChecking configured live providers:");
            for (label, cfg) in [
                ("scoring_llm", &config.scoring_llm),
                ("drafting_llm", &config.drafting_llm),
                ("embedding_llm", &config.embedding_llm),
            ] {
                match build_provider(cfg) {
                    Ok(provider) => match provider.health_check().await {
                        Ok(()) => println!(
                            "  [OK] {} ({} / {})",
                            label, cfg.provider, cfg.model
                        ),
                        Err(e) => println!(
                            "  [WARN] {} ({} / {}): {}",
                            label, cfg.provider, cfg.model, e
                        ),
                    },
                    Err(e) => println!("  [ERR] {} setup failed: {}", label, e),
                }
            }

            Ok(())
        }
        LlmAction::Show => {
            println!("\nLLM Configuration:\n");
            for (label, cfg) in [
                ("Scoring model", &config.scoring_llm),
                ("Drafting model", &config.drafting_llm),
                ("Embedding model", &config.embedding_llm),
            ] {
                println!("  {}:", label);
                println!("    Provider:  {}", cfg.provider);
                println!("    Model:     {}", cfg.model);
                println!(
                    "    Base URL:  {}",
                    cfg.base_url.as_deref().unwrap_or("(default)")
                );
                println!("    API key:   {}", mask_secret(cfg.api_key.as_deref()));
            }
            Ok(())
        }
        LlmAction::SetKey {
            provider,
            key,
            role,
            model,
            base_url,
        } => {
            let apply = |target: &mut LlmConfig, default_model: &str| {
                target.provider = provider.clone();
                target.api_key = if key.trim().is_empty() {
                    None
                } else {
                    Some(key.clone())
                };
                if let Some(ref m) = model {
                    target.model = m.clone();
                } else if target.provider != "openai" {
                    target.model = default_model.to_string();
                }
                if let Some(ref u) = base_url {
                    target.base_url = Some(u.clone());
                }
            };

            let default_scoring = default_model_for(&provider, true);
            let default_drafting = default_model_for(&provider, false);

            match role.to_lowercase().as_str() {
                "scoring" => apply(&mut config.scoring_llm, default_scoring),
                "drafting" => apply(&mut config.drafting_llm, default_drafting),
                "embedding" => apply(&mut config.embedding_llm, "text-embedding-3-small"),
                "all" => {
                    apply(&mut config.scoring_llm, default_scoring);
                    apply(&mut config.drafting_llm, default_drafting);
                    if !provider.eq_ignore_ascii_case("anthropic") {
                        apply(&mut config.embedding_llm, "text-embedding-3-small");
                    }
                }
                other => anyhow::bail!(
                    "Invalid --role '{}'. Expected scoring, drafting, embedding, or all",
                    other
                ),
            }

            let saved_path = config.save(cli_cfg)?;
            println!(
                "Updated {} configuration (key: {}) in {}",
                provider,
                mask_secret(if key.trim().is_empty() {
                    None
                } else {
                    Some(&key)
                }),
                saved_path.display()
            );
            Ok(())
        }
    }
}

fn default_model_for(provider: &str, cheap: bool) -> &'static str {
    match (provider.to_lowercase().as_str(), cheap) {
        ("anthropic", true) => "claude-3-5-haiku-latest",
        ("anthropic", false) => "claude-sonnet-4-20250514",
        ("openrouter", true) => "openai/gpt-4o-mini",
        ("openrouter", false) => "anthropic/claude-sonnet-4",
        ("gemini", true) => "gemini-2.5-flash",
        ("gemini", false) => "gemini-2.5-pro",
        ("ollama", _) => "llama3.1",
        (_, true) => "gpt-4o-mini",
        (_, false) => "gpt-4o",
    }
}

#[derive(Deserialize)]
struct TgGetMeResponse {
    ok: bool,
    result: Option<TgBotUser>,
    description: Option<String>,
}

#[derive(Deserialize)]
struct TgBotUser {
    id: i64,
    username: Option<String>,
    first_name: String,
}

/// Telegram management commands.
async fn cmd_telegram(
    action: TelegramAction,
    cli_cfg: Option<&str>,
    config: &mut AppConfig,
) -> Result<()> {
    match action {
        TelegramAction::Setup { token, chat_id } => {
            config.telegram.bot_token = Some(token.clone());
            if let Some(cid) = chat_id {
                config.telegram.chat_id = Some(cid);
            }
            config.telegram.enabled = true;

            let saved = config.save(cli_cfg)?;
            println!("Saved Telegram configuration to {}", saved.display());
            println!("   Bot token: {}", mask_secret(Some(&token)));
            if let Some(cid) = config.telegram.chat_id {
                println!("   Chat ID:   {}", cid);
            } else {
                println!("   Tip: pass --chat-id <ID> or set telegram.chat_id in config.toml");
            }
            println!("   Test with: get-hired telegram test");
            Ok(())
        }
        TelegramAction::Test => {
            let token = config
                .telegram
                .bot_token
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "No Telegram bot token configured. Run: get-hired telegram setup <TOKEN>"
                    )
                })?;

            let url = format!("https://api.telegram.org/bot{}/getMe", token);
            let resp: TgGetMeResponse = reqwest::Client::new()
                .get(&url)
                .send()
                .await
                .context("Failed to reach Telegram Bot API")?
                .json()
                .await
                .context("Failed to parse Telegram getMe response")?;

            if resp.ok {
                if let Some(bot) = resp.result {
                    println!(
                        "Telegram bot connected: {} (@{}, id: {})",
                        bot.first_name,
                        bot.username.as_deref().unwrap_or("unknown"),
                        bot.id
                    );
                } else {
                    println!("Telegram bot API returned ok=true");
                }
            } else {
                anyhow::bail!(
                    "Telegram API rejected token: {}",
                    resp.description.unwrap_or_else(|| "unknown error".to_string())
                );
            }
            Ok(())
        }
        TelegramAction::Show => {
            println!("\nTelegram Configuration:\n");
            println!("  Enabled:   {}", config.telegram.enabled);
            println!(
                "  Bot token: {}",
                mask_secret(config.telegram.bot_token.as_deref())
            );
            println!(
                "  Chat ID:   {}",
                config
                    .telegram
                    .chat_id
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "(not set)".to_string())
            );
            Ok(())
        }
    }
}

/// Config management commands.
fn cmd_config(action: ConfigAction, cli_cfg: Option<&str>, config: &AppConfig) -> Result<()> {
    match action {
        ConfigAction::Generate { output } => {
            let default_config = AppConfig::generate_default_config();
            match output {
                Some(path) => {
                    if let Some(parent) = PathBuf::from(&path).parent() {
                        if !parent.as_os_str().is_empty() {
                            std::fs::create_dir_all(parent)?;
                        }
                    }
                    std::fs::write(&path, &default_config)?;
                    println!("Config written to {}", path);
                }
                None => {
                    println!("{}", default_config);
                }
            }
            Ok(())
        }
        ConfigAction::Show => {
            let mut sanitized = config.clone();
            if sanitized.scoring_llm.api_key.is_some() {
                sanitized.scoring_llm.api_key = Some(mask_secret(config.scoring_llm.api_key.as_deref()));
            }
            if sanitized.drafting_llm.api_key.is_some() {
                sanitized.drafting_llm.api_key = Some(mask_secret(config.drafting_llm.api_key.as_deref()));
            }
            if sanitized.embedding_llm.api_key.is_some() {
                sanitized.embedding_llm.api_key = Some(mask_secret(config.embedding_llm.api_key.as_deref()));
            }
            if sanitized.telegram.bot_token.is_some() {
                sanitized.telegram.bot_token = Some(mask_secret(config.telegram.bot_token.as_deref()));
            }
            let resolved = toml::to_string_pretty(&sanitized)?;
            println!("{}", resolved);
            Ok(())
        }
        ConfigAction::Path => {
            println!("{}", AppConfig::resolve_config_path(cli_cfg).display());
            Ok(())
        }
    }
}

/// Export data in JSON or CSV format.
async fn cmd_export(
    what: &str,
    format: &str,
    output: Option<&str>,
    config: &AppConfig,
) -> Result<()> {
    let db = Database::new(&config.database_path).await?;

    let rendered = match (what.to_lowercase().as_str(), format.to_lowercase().as_str()) {
        ("evidence", "csv") => {
            let rows = EvidenceRepo::all(db.pool()).await?;
            let mut out = String::from("id,category,claim,source,details,created_at\n");
            for r in rows {
                out.push_str(&format!(
                    "{},{},{},{},{},{}\n",
                    csv_escape(&r.id),
                    csv_escape(&r.category),
                    csv_escape(&r.claim),
                    csv_escape(&r.source),
                    csv_escape(r.details.as_deref().unwrap_or("")),
                    csv_escape(&r.created_at),
                ));
            }
            out
        }
        ("opportunities", "csv") => {
            let rows = OpportunityRepo::recent(db.pool(), 1000).await?;
            let mut out = String::from("id,stage,company,title,source,score,url,created_at\n");
            for r in rows {
                out.push_str(&format!(
                    "{},{},{},{},{},{},{},{}\n",
                    csv_escape(&r.id),
                    csv_escape(&r.stage),
                    csv_escape(&r.company),
                    csv_escape(&r.title),
                    csv_escape(&r.source),
                    r.score.map(|s| format!("{:.2}", s)).unwrap_or_default(),
                    csv_escape(r.url.as_deref().unwrap_or("")),
                    csv_escape(&r.created_at),
                ));
            }
            out
        }
        ("audit", "csv") => {
            let rows = AuditRepo::recent(db.pool(), 1000).await?;
            let mut out = String::from("id,event_kind,opportunity_id,data,created_at\n");
            for r in rows {
                out.push_str(&format!(
                    "{},{},{},{},{}\n",
                    r.id,
                    csv_escape(&r.event_kind),
                    csv_escape(r.opportunity_id.as_deref().unwrap_or("")),
                    csv_escape(r.data.as_deref().unwrap_or("")),
                    csv_escape(&r.created_at),
                ));
            }
            out
        }
        (target, "json") => {
            let val = match target {
                "evidence" => serde_json::to_value(EvidenceRepo::all(db.pool()).await?)?,
                "opportunities" => {
                    serde_json::to_value(OpportunityRepo::recent(db.pool(), 1000).await?)?
                }
                "audit" => serde_json::to_value(AuditRepo::recent(db.pool(), 1000).await?)?,
                "profile" => serde_json::to_value(ProfileRepo::load(db.pool()).await?)?,
                "all" => serde_json::json!({
                    "profile": ProfileRepo::load(db.pool()).await?,
                    "evidence": EvidenceRepo::all(db.pool()).await?,
                    "opportunities": OpportunityRepo::recent(db.pool(), 1000).await?,
                    "audit_log": AuditRepo::recent(db.pool(), 1000).await?,
                }),
                other => anyhow::bail!(
                    "Unknown export target '{}'. Expected: opportunities, evidence, audit, profile, all",
                    other
                ),
            };
            serde_json::to_string_pretty(&val)?
        }
        (other, fmt_name) => {
            anyhow::bail!(
                "Unsupported export combination target='{}', format='{}'. Use json or csv (for evidence/opportunities/audit).",
                other,
                fmt_name
            );
        }
    };

    db.close().await;

    match output {
        Some(path) => {
            std::fs::write(path, &rendered)?;
            println!("Exported '{}' ({}) to {}", what, format, path);
        }
        None => println!("{}", rendered),
    }

    Ok(())
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Show audit log.
async fn cmd_audit(limit: i64, kind: Option<&str>, config: &AppConfig) -> Result<()> {
    let db = Database::new(&config.database_path).await?;
    let entries = match kind {
        Some(k) => AuditRepo::by_kind(db.pool(), k).await?,
        None => AuditRepo::recent(db.pool(), limit).await?,
    };

    if entries.is_empty() {
        println!("No audit log entries.");
    } else {
        println!("\nAudit Log ({} entries):\n", entries.len());
        for entry in &entries {
            println!(
                "  [{}] {} | opp: {} | {}",
                entry.created_at,
                entry.event_kind,
                entry.opportunity_id.as_deref().unwrap_or("-"),
                entry.data.as_deref().unwrap_or("-")
            );
        }
    }

    db.close().await;
    Ok(())
}

