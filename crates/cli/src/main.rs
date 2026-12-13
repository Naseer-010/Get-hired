//! get-hired CLI entry point.
//!
//! Routes CLI commands to their handlers and manages the application lifecycle.

use std::collections::HashMap;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use clap::Parser;
use serde::Deserialize;
use tokio_stream::StreamExt;
use tracing::{info, warn};
use tracing_subscriber::{fmt, EnvFilter};

use get_hired_channels::{format_digest_messages, MockChannel, TelegramChannel};
use get_hired_cli::config::{mask_secret, AppConfig};
use get_hired_cli::{
    chat, profile, runtime, tui, AnswersAction, ApplyAction, Cli, Commands, ConfigAction,
    DraftsAction, GmailAction, LlmAction, McpAction, ProfileAction, SourcesAction, TelegramAction,
};
use get_hired_core::traits::{Channel, Outbound, OutboundKind, Source, SourceContext, Tool};
use get_hired_core::types::{ApplicationStatus, DraftStatus};
use get_hired_llm::build_provider;
use get_hired_llm::config::LlmConfig;
use get_hired_llm::faux::FauxProvider;
use get_hired_llm::provider::{ChatMessage, CompletionRequest, EmbeddingRequest, LlmProvider};
use get_hired_outreach::GmailClient;
use get_hired_pipeline::{start_scheduler, DatabaseMcpBackend, RunOptions};
use get_hired_plugin_api::{
    serve_stdio, McpClientManager, McpServerSpec, PluginRegistry, PLUGIN_API_VERSION,
    PLUGIN_PROTOCOL_VERSION,
};
use get_hired_sources::{
    AshbySource, FauxSource, GreenhouseSource, HnSource, LeverSource, RssSource, WorkableSource,
    YcSource, DEFAULT_YC_HIRING_URL,
};
use get_hired_store::repos::{
    AnswerBankRepo, ApplicationRepo, AuditRepo, DraftRepo, EvidenceRepo, FollowupRepo,
    OpportunityRepo, ProfileRepo, SentMessageRepo,
};
use get_hired_store::Database;

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    let mut config =
        AppConfig::load(cli.config.as_deref()).context("Failed to load configuration")?;
    config.apply_cli_overrides(cli.dry_run);
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(cli.log_level.as_deref().unwrap_or(&config.log_level)));

    // When running MCP stdio server (`get-hired mcp serve`), stdout is reserved
    // exclusively for JSON-RPC frames — write logs to stderr!
    let log_to_stderr = matches!(
        cli.command,
        Commands::Mcp {
            action: McpAction::Serve
        }
    );

    if log_to_stderr {
        fmt()
            .with_env_filter(filter)
            .with_writer(std::io::stderr)
            .with_target(false)
            .compact()
            .init();
    } else {
        fmt()
            .with_env_filter(filter)
            .with_target(false)
            .compact()
            .init();
    }

    info!("get-hired v{}", env!("CARGO_PKG_VERSION"));

    let cfg_path = cli.config.as_deref();

    match cli.command {
        Commands::Setup { section } => {
            get_hired_cli::settings::setup(
                &mut config,
                &AppConfig::resolve_config_path(cfg_path),
                section.as_deref(),
            )
            .await
        }
        Commands::Settings { action } => {
            use get_hired_cli::SettingsAction;
            let path = AppConfig::resolve_config_path(cfg_path);
            match action {
                None => get_hired_cli::settings::setup(&mut config, &path, Some("menu")).await?,
                Some(SettingsAction::Show) => {
                    println!("{}", get_hired_cli::settings::show(&config, None)?)
                }
                Some(SettingsAction::Get { key }) => {
                    println!("{}", get_hired_cli::settings::show(&config, Some(&key))?)
                }
                Some(SettingsAction::Set { key, value }) => {
                    get_hired_cli::settings::set(&mut config, &path, &key, &value).await?
                }
            }
            Ok(())
        }
        Commands::Model { role, model } => {
            get_hired_cli::settings::choose_model(
                &mut config,
                &AppConfig::resolve_config_path(cfg_path),
                role.as_deref(),
                model.as_deref(),
            )
            .await
        }
        Commands::Link { service, chat_id } => {
            anyhow::ensure!(
                service.eq_ignore_ascii_case("telegram"),
                "Supported integration: telegram"
            );
            get_hired_cli::link::telegram(
                &mut config,
                &AppConfig::resolve_config_path(cfg_path),
                chat_id,
            )
            .await
        }
        Commands::Unlink { service } => {
            get_hired_cli::link::unlink(
                &mut config,
                &AppConfig::resolve_config_path(cfg_path),
                &service,
            )
            .await
        }
        Commands::Doctor { probe_models } => {
            get_hired_cli::doctor::check(&config, probe_models).await
        }
        Commands::Suggestions => {
            let db = Database::new(&config.database_path).await?;
            let profile = ProfileRepo::load(db.pool())
                .await?
                .context("Ingest a profile first")?;
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &get_hired_store::repos::LearningRepo::suggestions(
                        db.pool(),
                        &profile.id.to_string()
                    )
                    .await?
                )?
            );
            Ok(())
        }
        Commands::Actions { action } => {
            use get_hired_cli::ActionsAction;
            use get_hired_store::repos::ActionRepo;
            let db = Database::new(&config.database_path).await?;
            match action {
                ActionsAction::List => println!(
                    "{}",
                    serde_json::to_string_pretty(&ActionRepo::pending(db.pool()).await?)?
                ),
                ActionsAction::Retry {
                    id,
                    confirmed_not_sent,
                } => {
                    anyhow::ensure!(
                        confirmed_not_sent,
                        "Confirm no message was sent before clearing an intent"
                    );
                    ActionRepo::retry(db.pool(), &id).await?;
                    println!("Cleared uncertain intent {id}; re-review and approve the draft when ready.");
                }
                ActionsAction::Reconcile {
                    id,
                    message_id,
                    thread_id,
                } => {
                    anyhow::ensure!(
                        ActionRepo::get(db.pool(), &id).await?.is_some(),
                        "Unknown action ID"
                    );
                    anyhow::ensure!(
                        !message_id.trim().is_empty() && !thread_id.trim().is_empty(),
                        "Gmail receipt IDs are required"
                    );
                    let receipt = get_hired_outreach::SendReceipt {
                        gmail_message_id: message_id,
                        gmail_thread_id: thread_id,
                        dry_run: false,
                    };
                    ActionRepo::receipt(db.pool(), &id, &serde_json::to_string(&receipt)?).await?;
                    println!("Receipt saved. Run drafts approve {id} to finish local tracking without another send.");
                }
            }
            Ok(())
        }
        Commands::Monitor => {
            let db = Database::new(&config.database_path).await?;
            for notice in get_hired_cli::monitoring::poll(&config, &db).await? {
                println!("{notice}");
            }
            Ok(())
        }
        Commands::Feedback {
            opportunity_id,
            choice,
            reset,
        } => {
            let db = Database::new(&config.database_path).await?;
            let profile = ProfileRepo::load(db.pool())
                .await?
                .context("Ingest a profile first")?;
            let id = profile.id.to_string();
            if reset {
                get_hired_store::repos::LearningRepo::reset(db.pool(), &id).await?;
            } else if let Some(opp) = opportunity_id {
                let choice = choice.context(
                    "Specify prefer, avoid, replied, interviewed, offer, rejected, or withdrawn",
                )?;
                anyhow::ensure!(
                    matches!(
                        choice.as_str(),
                        "prefer"
                            | "avoid"
                            | "replied"
                            | "interviewed"
                            | "offer"
                            | "rejected"
                            | "withdrawn"
                    ),
                    "Unknown feedback choice"
                );
                OpportunityRepo::get_by_id(db.pool(), &opp).await?;
                get_hired_store::repos::LearningRepo::record(
                    db.pool(),
                    &id,
                    &format!("explicit:{opp}"),
                    &opp,
                    &choice,
                    None,
                )
                .await?;
            } else {
                anyhow::ensure!(choice.is_none(), "Specify an opportunity ID");
            }
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &get_hired_store::repos::LearningRepo::list(db.pool(), &id).await?
                )?
            );
            Ok(())
        }
        Commands::Init { path, quiet } => cmd_init(&path, cfg_path, &config, quiet).await,
        Commands::Profile { action } => cmd_profile(action, &config).await,
        Commands::Sources { action } => cmd_sources(action, cfg_path, &mut config).await,
        Commands::Serve { foreground, faux } => {
            cmd_serve(foreground, faux, &config, cfg_path, cli.dry_run).await
        }
        Commands::Run {
            stages,
            limit,
            faux,
            send_digest,
            filter,
        } => cmd_run(stages, limit, faux, send_digest, filter, &config).await,
        Commands::Drafts { action } => cmd_drafts(action, &config).await,
        Commands::Apply { action } => cmd_apply(action, &config).await,
        Commands::Answers { action } => cmd_answers(action, &config).await,
        Commands::Gmail { action } => cmd_gmail(action, cfg_path, &mut config).await,
        Commands::Status => cmd_status(&config).await,
        Commands::Tui { faux } => cmd_tui(faux, &config).await,
        Commands::Chat { faux } => chat::run_chat_with_path(config.clone(), faux, cfg_path).await,
        Commands::Llm { action } => cmd_llm(action, cfg_path, &mut config).await,
        Commands::Telegram { action } => cmd_telegram(action, cfg_path, &mut config).await,
        Commands::Mcp { action } => cmd_mcp(action, cfg_path, &mut config).await,
        Commands::Plugins => cmd_plugins(&config),
        Commands::Config { action } => cmd_config(action, cfg_path, &mut config),
        Commands::Export {
            what,
            format,
            output,
        } => cmd_export(&what, &format, output.as_deref(), &config).await,
        Commands::Audit { limit, kind } => cmd_audit(limit, kind.as_deref(), &config).await,
    }
}

/// Initialize a new get-hired workspace.
async fn cmd_init(
    path: &str,
    cli_cfg: Option<&str>,
    config: &AppConfig,
    quiet: bool,
) -> Result<()> {
    let mut cfg = config.clone();
    let config_path = if path == "." {
        AppConfig::resolve_config_path(cli_cfg)
    } else {
        let base = PathBuf::from(path);
        let data = base.join("data");
        cfg.data_dir = data.to_string_lossy().to_string();
        cfg.database_path = data.join("get-hired.db").to_string_lossy().to_string();
        cfg.apply.screenshots_dir = data.join("screenshots").to_string_lossy().to_string();
        cli_cfg
            .map(PathBuf::from)
            .unwrap_or_else(|| base.join("config.toml"))
    };

    std::fs::create_dir_all(&cfg.data_dir)
        .with_context(|| format!("Failed to create data directory: {}", cfg.data_dir))?;
    std::fs::create_dir_all(&cfg.apply.screenshots_dir).with_context(|| {
        format!(
            "Failed to create screenshots directory: {}",
            cfg.apply.screenshots_dir
        )
    })?;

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

    if quiet {
        return Ok(());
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
    println!("  5. Run pipeline:        get-hired run --faux --stages discover,score,research,draft,apply");
    println!("  6. Open TUI dashboard:  get-hired tui");
    println!("  7. Start agent server:  get-hired serve --foreground");
    println!("  8. Start MCP server:    get-hired mcp serve");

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
            let owned_parser: Option<Arc<dyn LlmProvider>> = if faux {
                Some(Arc::new(FauxProvider::new()))
            } else {
                build_provider(&config.drafting_llm).ok()
            };

            let owned_embed: Option<Arc<dyn LlmProvider>> = if no_embed {
                None
            } else if faux {
                Some(Arc::new(FauxProvider::new()))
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
        ProfileAction::History => {
            let db = Database::new(&config.database_path).await?;
            let p = ProfileRepo::load(db.pool())
                .await?
                .context("Ingest a profile first")?;
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &get_hired_store::repos::LearningRepo::history(db.pool(), &p.id.to_string())
                        .await?
                )?
            );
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

/// Source discovery configuration & preview commands.
async fn cmd_sources(
    action: SourcesAction,
    cli_cfg: Option<&str>,
    config: &mut AppConfig,
) -> Result<()> {
    match action {
        SourcesAction::List => {
            let s = &config.sources;
            println!("\nConfigured Discovery Sources:\n");
            println!(
                "  YC Directory:      {} (batches: {:?})",
                s.yc_enabled, s.yc_batches
            );
            println!("  HN Who is Hiring:  {}", s.hn_enabled);
            println!("  Remotive:          {}", s.remotive_enabled);
            println!("  Greenhouse boards: {:?}", s.greenhouse_boards);
            println!("  Lever companies:   {:?}", s.lever_companies);
            println!("  Ashby boards:      {:?}", s.ashby_boards);
            println!("  Workable accounts: {:?}", s.workable_accounts);
            println!("  RSS feeds:         {:?}", s.rss_feeds);
            println!("  Keyword filters:   {:?}", s.keywords);
            Ok(())
        }
        SourcesAction::Add { kind, value } => {
            let list = source_vec_mut(&mut config.sources, &kind)?;
            if !list.contains(&value) {
                list.push(value.clone());
            }
            let saved = config.save(cli_cfg)?;
            println!("Added '{}' to {} in {}", value, kind, saved.display());
            Ok(())
        }
        SourcesAction::Remove { kind, value } => {
            let list = source_vec_mut(&mut config.sources, &kind)?;
            list.retain(|item| item != &value);
            let saved = config.save(cli_cfg)?;
            println!("Removed '{}' from {} in {}", value, kind, saved.display());
            Ok(())
        }
        SourcesAction::Toggle { source, enabled } => {
            match source.to_lowercase().as_str() {
                "yc" | "yc_directory" => config.sources.yc_enabled = enabled,
                "hn" | "hacker_news" => config.sources.hn_enabled = enabled,
                "remotive" => config.sources.remotive_enabled = enabled,
                other => anyhow::bail!("Unknown built-in source '{}'. Use 'yc' or 'hn'.", other),
            }
            let saved = config.save(cli_cfg)?;
            println!("Set {} enabled={} in {}", source, enabled, saved.display());
            Ok(())
        }
        SourcesAction::Test {
            source,
            limit,
            filter,
        } => {
            let src: Arc<dyn Source> = match source.to_lowercase().as_str() {
                "yc" | "yc_directory" => Arc::new(YcSource::with_endpoint(
                    DEFAULT_YC_HIRING_URL,
                    config.sources.yc_batches.clone(),
                )?),
                "hn" | "hacker_news" => Arc::new(HnSource::new()?),
                "greenhouse" => Arc::new(GreenhouseSource::new(
                    config.sources.greenhouse_boards.clone(),
                )?),
                "lever" => Arc::new(LeverSource::new(config.sources.lever_companies.clone())?),
                "ashby" => Arc::new(AshbySource::new(config.sources.ashby_boards.clone())?),
                "workable" => Arc::new(WorkableSource::new(
                    config.sources.workable_accounts.clone(),
                )?),
                "rss" => Arc::new(RssSource::new(config.sources.rss_feeds.clone())?),
                "remotive" => Arc::new(get_hired_sources::RemotiveSource::new()?),
                "faux" => Arc::new(FauxSource::new()),
                other => anyhow::bail!(
                    "Unknown source '{}'. Use yc, hn, greenhouse, lever, ashby, workable, rss, or faux.",
                    other
                ),
            };

            let ctx = SourceContext {
                last_fetch: None,
                max_results: limit,
                filters: filter,
            };
            let items = src.fetch(&ctx).await?;
            println!("\nFetched {} items from {}:\n", items.len(), src.name());
            for item in items {
                println!(
                    "  • {} — {} ({})",
                    item.company,
                    item.title,
                    item.url.as_deref().unwrap_or("-")
                );
            }
            Ok(())
        }
    }
}

fn source_vec_mut<'a>(
    sources: &'a mut get_hired_cli::config::SourcesConfig,
    kind: &str,
) -> Result<&'a mut Vec<String>> {
    match kind.to_lowercase().as_str() {
        "greenhouse" => Ok(&mut sources.greenhouse_boards),
        "lever" => Ok(&mut sources.lever_companies),
        "ashby" => Ok(&mut sources.ashby_boards),
        "workable" => Ok(&mut sources.workable_accounts),
        "rss" => Ok(&mut sources.rss_feeds),
        "yc-batch" => Ok(&mut sources.yc_batches),
        "keyword" => Ok(&mut sources.keywords),
        other => anyhow::bail!(
            "Unknown source kind '{}'. Expected greenhouse, lever, ashby, workable, rss, yc-batch, or keyword.",
            other
        ),
    }
}

/// Start the long-running agent server (scheduler + Telegram bot + pipeline).
async fn cmd_serve(
    foreground: bool,
    faux: bool,
    initial: &AppConfig,
    config_path: Option<&str>,
    force_dry_run: bool,
) -> Result<()> {
    let _service_lock = get_hired_cli::service::ServiceLock::acquire(&initial.database_path)?;
    if !foreground {
        println!("Running in foreground. Launchers can enable supervised background startup.");
    }
    let path = AppConfig::resolve_config_path(config_path);
    let mut config = initial.clone();
    loop {
        let db = Database::new(&config.database_path).await?;
        anyhow::ensure!(
            ProfileRepo::load(db.pool()).await?.is_some(),
            "Ingest a profile before starting serve"
        );
        let (pipeline, tg_opt) = runtime::build_pipeline(&config, &db, faux, None).await?;

        println!("Starting get-hired agent server...");
        println!("   Database:       {}", config.database_path);
        println!("   Dry-run:        {}", config.dry_run);
        println!("   Faux mode:      {}", faux);
        println!("   Discover cron:  {}", config.schedule.discover_cron);
        println!("   Track cron:     {}", config.schedule.track_cron);
        println!("   Digest cron:    {}", config.schedule.digest_cron);
        println!(
            "   Telegram:       {}",
            if tg_opt.is_some() {
                "connected (polling)"
            } else {
                "disabled"
            }
        );
        println!(
            "   Gmail OAuth2:   {}",
            if config.gmail.enabled && config.gmail.refresh_token.is_some() {
                "configured"
            } else {
                "dry-run/unconfigured"
            }
        );

        let monitor_task = if !faux
            && (config.monitoring.github_enabled || !config.monitoring.resume_paths.is_empty())
        {
            Some(get_hired_cli::monitoring::spawn(config.clone(), db.clone()))
        } else {
            None
        };
        let mut sched = start_scheduler(pipeline.clone(), &config.schedule).await?;

        let mut tg_poll_handle = None;
        let mut inbound_task = None;
        if let Some(tg) = tg_opt {
            tg_poll_handle = Some(tg.spawn_polling());
            let mut events = tg.events();
            let p_clone = pipeline.clone();
            inbound_task = Some(tokio::spawn(async move {
                while let Some(ev) = events.next().await {
                    p_clone.handle_inbound(ev).await;
                }
            }));
        }

        let startup_pipeline = pipeline.clone();
        let startup_limit = config.schedule.max_per_source;
        let startup_task = tokio::spawn(async move {
            let options = RunOptions {
                run_draft: true,
                run_apply: true,
                run_track: true,
                send_digest: false,
                limit: startup_limit,
                ..Default::default()
            };
            match startup_pipeline.run_once(&options).await {
                Ok(report) => {
                    info!(errors = ?report.errors, "Startup recovery/discovery pass completed")
                }
                Err(error) => {
                    tracing::error!(%error, "Startup recovery pass failed; scheduler will retry")
                }
            }
        });
        println!("\nAgent server running. Press Ctrl+C to stop.\n");

        let pause_task = get_hired_cli::service::watch_pause(pipeline.clone());
        let mut monitor_task = monitor_task;
        enum EpochExit {
            Stop,
            Reload(Box<AppConfig>),
            Worker(String),
        }
        let reason = tokio::select! {
            result = get_hired_cli::service::shutdown_signal() => { result?; EpochExit::Stop },
            next = get_hired_cli::service::wait_for_configuration(path.clone(), &config, force_dry_run) => EpochExit::Reload(Box::new(next)),
            result = async { if let Some(handle) = &mut monitor_task { handle.await } else { futures::future::pending().await } } => EpochExit::Worker(format!("Profile monitor stopped unexpectedly: {result:?}")),
            result = async { if let Some(handle) = &mut tg_poll_handle { handle.await } else { futures::future::pending().await } } => EpochExit::Worker(format!("Telegram polling stopped unexpectedly: {result:?}")),
            result = async { if let Some(handle) = &mut inbound_task { handle.await } else { futures::future::pending().await } } => EpochExit::Worker(format!("Telegram command worker stopped unexpectedly: {result:?}")),
        };
        // Stop polling first so /link can pair without racing the old getUpdates request.
        pause_task.abort();
        if let Some(handle) = tg_poll_handle.take() {
            handle.abort();
            let _ = handle.await;
        }
        if let Some(handle) = monitor_task.take() {
            handle.abort();
        }
        let _ = sched.shutdown().await;
        info!("Draining approved actions before stopping or rebuilding the service");
        if tokio::time::timeout(std::time::Duration::from_secs(60), pipeline.quiesce())
            .await
            .is_err()
        {
            tracing::warn!("Shutdown drain timed out; durable delivery intents require reconciliation if an action was interrupted");
        }
        startup_task.abort();
        if let Some(handle) = inbound_task.take() {
            handle.abort();
        }
        match reason {
            EpochExit::Reload(next) => {
                if serde_json::to_value(&next.telegram)? != serde_json::to_value(&config.telegram)?
                {
                    get_hired_store::repos::LearningRepo::reset_notification_markers(db.pool())
                        .await?;
                }
                db.close().await;
                config = *next;
                println!("Settings reloaded; continuing with the updated configuration.");
            }
            EpochExit::Stop => {
                db.close().await;
                println!("Agent server stopped.");
                return Ok(());
            }
            EpochExit::Worker(error) => {
                db.close().await;
                anyhow::bail!(error);
            }
        }
    }
}

/// Run the pipeline once.
async fn cmd_run(
    stages: Option<Vec<String>>,
    limit: usize,
    faux: bool,
    send_digest: bool,
    filter: Vec<String>,
    config: &AppConfig,
) -> Result<()> {
    let db = Database::new(&config.database_path).await?;

    let mut opts = match stages {
        Some(list) => {
            let lower: Vec<String> = list.into_iter().map(|s| s.to_lowercase()).collect();
            RunOptions {
                run_discover: lower.iter().any(|s| s == "discover"),
                run_score: lower.iter().any(|s| s == "score"),
                run_research: lower.iter().any(|s| s == "research"),
                run_draft: lower.iter().any(|s| s == "draft"),
                run_apply: lower.iter().any(|s| s == "apply"),
                run_track: lower.iter().any(|s| s == "track"),
                send_digest: send_digest || lower.iter().any(|s| s == "digest"),
                limit,
                digest_limit: config.schedule.digest_limit,
                filters: if filter.is_empty() {
                    config.sources.keywords.clone()
                } else {
                    filter
                },
            }
        }
        None => RunOptions {
            run_discover: true,
            run_score: true,
            run_research: true,
            run_draft: true,
            run_apply: config.apply.enabled,
            run_track: true,
            send_digest,
            limit,
            digest_limit: config.schedule.digest_limit,
            filters: if filter.is_empty() {
                config.sources.keywords.clone()
            } else {
                filter
            },
        },
    };

    let mock_ch = if faux && (opts.send_digest || opts.run_draft || opts.run_apply) {
        Some(Arc::new(MockChannel::new()))
    } else {
        None
    };

    let override_ch: Option<Arc<dyn Channel>> =
        mock_ch.as_ref().map(|m| m.clone() as Arc<dyn Channel>);

    if opts.send_digest && !faux && !config.telegram.enabled {
        warn!("--send-digest requested but Telegram is disabled; skipping delivery.");
        opts.send_digest = false;
    }

    let (pipeline, _) = runtime::build_pipeline(config, &db, faux, override_ch).await?;
    let report = pipeline.run_once(&opts).await?;

    println!(
        "\nPipeline Run Complete (faux={}, dry_run={}):",
        faux, config.dry_run
    );
    println!("   Discovered:              {}", report.discovered);
    println!("   Deduped (skipped):       {}", report.deduped_skipped);
    println!("   Scored:                  {}", report.scored);
    println!("   Above threshold:         {}", report.above_threshold);
    println!(
        "   Below threshold skipped: {}",
        report.below_threshold_skipped
    );
    println!("   Dossiers researched:     {}", report.researched);
    println!("   Drafts generated:        {}", report.drafts_generated);
    println!("   Auto-sent:               {}", report.auto_sent);
    println!("   Applications filled:     {}", report.applications_filled);
    println!(
        "   Applications submitted:  {}",
        report.applications_submitted
    );
    println!("   CAPTCHAs paused:         {}", report.captchas_paused);
    println!("   Questions asked:         {}", report.questions_asked);
    println!("   Replies detected:        {}", report.replies_detected);
    println!("   Follow-ups prepared:     {}", report.followups_prepared);
    println!("   Digest items delivered:  {}", report.digest_items_sent);

    if let Some(m) = mock_ch {
        let msgs = m.sent_messages();
        if !msgs.is_empty() {
            println!("\n--- Mock Telegram Messages ({}) ---", msgs.len());
            for msg in msgs {
                println!("{}\n", msg.text);
            }
        }
    }

    if !report.errors.is_empty() {
        println!("\nWarnings/Errors ({}):", report.errors.len());
        for err in &report.errors {
            println!("   * {}", err);
        }
    }

    db.close().await;
    Ok(())
}

/// Draft management commands (list, show, approve, edit, skip).
async fn cmd_drafts(action: DraftsAction, config: &AppConfig) -> Result<()> {
    let db = Database::new(&config.database_path).await?;

    match action {
        DraftsAction::List { status } => {
            let rows = match status.as_deref() {
                Some(s) => match parse_draft_status(s) {
                    Some(parsed) => DraftRepo::by_status(db.pool(), parsed, 100)
                        .await?
                        .into_iter()
                        .map(|d| {
                            (
                                d.id.to_string(),
                                d.status.as_str().to_string(),
                                d.channel.to_string(),
                                d.subject,
                            )
                        })
                        .collect::<Vec<_>>(),
                    None => {
                        eprintln!(
                            "Unknown status '{}'. Valid: pending_approval, approved, sent, edited, skipped, generated",
                            s
                        );
                        db.close().await;
                        return Ok(());
                    }
                },
                None => DraftRepo::recent(db.pool(), 50)
                    .await?
                    .into_iter()
                    .map(|r| (r.id, r.status, r.channel, r.subject))
                    .collect::<Vec<_>>(),
            };

            if rows.is_empty() {
                println!("No drafts found.");
            } else {
                println!("\nOutreach Drafts ({}):\n", rows.len());
                for (id, st, ch, subj) in rows {
                    println!(
                        "  {} | [{:16}] {:8} | {}",
                        &id[..8.min(id.len())],
                        st,
                        ch,
                        subj.as_deref().unwrap_or("(DM)")
                    );
                }
            }
        }
        DraftsAction::Show { id } => {
            let full_id = resolve_draft_id(&db, &id).await?;
            let d = DraftRepo::get_by_id(db.pool(), &full_id).await?;
            println!("\nDraft {}", d.id);
            println!("  Status:   {:?}", d.status);
            println!("  Channel:  {}", d.channel);
            println!("  Subject:  {}", d.subject.as_deref().unwrap_or("(none)"));
            println!("  Hook:     {}", d.hook.as_deref().unwrap_or("-"));
            println!("  Evidence: {} refs", d.evidence_refs.len());
            println!("\n{}\n", d.body);
        }
        DraftsAction::Approve { id, faux } => {
            let full_id = resolve_draft_id(&db, &id).await?;
            let (pipeline, _) = runtime::build_pipeline(config, &db, faux, None).await?;
            let msg = pipeline
                .approve_draft(&full_id, "cli:operator", "cli")
                .await?;
            println!("{}", msg);
        }
        DraftsAction::Regenerate { id } => {
            let full_id = resolve_draft_id(&db, &id).await?;
            let (pipeline, _) = runtime::build_pipeline(config, &db, false, None).await?;
            println!(
                "New draft awaiting review: {}",
                pipeline.regenerate_draft(&full_id).await?
            );
        }
        DraftsAction::Handoff { id } => {
            let full_id = resolve_draft_id(&db, &id).await?;
            let (pipeline, _) = runtime::build_pipeline(config, &db, false, None).await?;
            println!(
                "{}",
                serde_json::to_string_pretty(&pipeline.draft_handoff(&full_id).await?)?
            );
        }
        DraftsAction::Complete { id, receipt } => {
            let full_id = resolve_draft_id(&db, &id).await?;
            let (pipeline, _) = runtime::build_pipeline(config, &db, false, None).await?;
            pipeline.complete_manual_draft(&full_id, &receipt).await?;
            println!("Recorded manual delivery of {full_id}");
        }
        DraftsAction::Edit { id, body } => {
            let full_id = resolve_draft_id(&db, &id).await?;
            let (pipeline, _) = runtime::build_pipeline(config, &db, false, None).await?;
            pipeline.edit_draft(&full_id, &body).await?;
            println!("Updated draft {}", full_id);
        }
        DraftsAction::Skip { id } => {
            let full_id = resolve_draft_id(&db, &id).await?;
            let (pipeline, _) = runtime::build_pipeline(config, &db, false, None).await?;
            pipeline.skip_draft(&full_id).await?;
            println!("Skipped draft {}", full_id);
        }
    }

    db.close().await;
    Ok(())
}

async fn resolve_draft_id(db: &Database, id_or_prefix: &str) -> Result<String> {
    let recent = DraftRepo::recent(db.pool(), 500).await?;
    let matches: Vec<String> = recent
        .into_iter()
        .map(|r| r.id)
        .filter(|id| id == id_or_prefix || id.starts_with(id_or_prefix))
        .collect();
    match matches.len() {
        0 => anyhow::bail!("No draft matching '{}'", id_or_prefix),
        1 => Ok(matches.into_iter().next().unwrap()),
        _ => anyhow::bail!(
            "Ambiguous draft prefix '{}'; provide more characters",
            id_or_prefix
        ),
    }
}

/// Parse a CLI `--status` string into a [`DraftStatus`] variant.
fn parse_draft_status(status: &str) -> Option<DraftStatus> {
    match status.to_lowercase().as_str() {
        "pending" | "pending_approval" => Some(DraftStatus::PendingApproval),
        "sent" => Some(DraftStatus::Sent),
        "approved" => Some(DraftStatus::Approved),
        "skipped" => Some(DraftStatus::Skipped),
        "edited" => Some(DraftStatus::Edited),
        "generated" => Some(DraftStatus::Generated),
        _ => None,
    }
}

/// Automated ATS application management commands (list, show, approve, skip, complete).
async fn cmd_apply(action: ApplyAction, config: &AppConfig) -> Result<()> {
    let db = Database::new(&config.database_path).await?;

    match action {
        ApplyAction::List { status } => {
            let rows = match status.as_deref() {
                Some(s) => {
                    let parsed = match s.to_lowercase().as_str() {
                        "filling" => ApplicationStatus::Filling,
                        "pending" | "pending_approval" => ApplicationStatus::PendingApproval,
                        "approved" => ApplicationStatus::Approved,
                        "submitted" => ApplicationStatus::Submitted,
                        "failed" => ApplicationStatus::Failed,
                        "skipped" => ApplicationStatus::Skipped,
                        other => anyhow::bail!(
                            "Unknown application status '{}'. Expected: filling, pending_approval, approved, submitted, failed, skipped",
                            other
                        ),
                    };
                    ApplicationRepo::by_status(db.pool(), parsed, 100)
                        .await?
                        .into_iter()
                        .map(|a| {
                            (
                                a.id.to_string(),
                                a.status.as_str().to_string(),
                                a.platform.to_string(),
                                a.opportunity_id.to_string(),
                                a.screenshot_path,
                            )
                        })
                        .collect::<Vec<_>>()
                }
                None => ApplicationRepo::recent(db.pool(), 100)
                    .await?
                    .into_iter()
                    .map(|r| {
                        (
                            r.id,
                            r.status,
                            r.platform,
                            r.opportunity_id,
                            r.screenshot_path,
                        )
                    })
                    .collect::<Vec<_>>(),
            };

            if rows.is_empty() {
                println!("No applications found.");
            } else {
                println!("\nATS Applications ({}):\n", rows.len());
                for (id, st, plat, opp_id, shot) in rows {
                    let opp_label = OpportunityRepo::get_by_id(db.pool(), &opp_id)
                        .await
                        .map(|o| format!("{} @ {}", o.title, o.company))
                        .unwrap_or_else(|_| opp_id[..8.min(opp_id.len())].to_string());
                    println!(
                        "  {} | [{:16}] {:10} | {} | shot: {}",
                        &id[..8.min(id.len())],
                        st,
                        plat,
                        opp_label,
                        shot.as_deref().unwrap_or("-")
                    );
                }
            }
        }
        ApplyAction::Show { id } => {
            let full_id = resolve_application_id(&db, &id).await?;
            let app = ApplicationRepo::get_by_id(db.pool(), &full_id).await?;
            let opp_label = OpportunityRepo::get_by_id(db.pool(), &app.opportunity_id.to_string())
                .await
                .map(|o| {
                    format!(
                        "{} at {} ({})",
                        o.title,
                        o.company,
                        o.url.as_deref().unwrap_or("-")
                    )
                })
                .unwrap_or_else(|_| app.opportunity_id.to_string());

            println!("\nApplication {}", app.id);
            println!("  Opportunity:  {}", opp_label);
            println!("  Platform:     {}", app.platform);
            println!("  Status:       {}", app.status.as_str());
            println!(
                "  Screenshot:   {}",
                app.screenshot_path.as_deref().unwrap_or("-")
            );
            println!(
                "  Submitted at: {}",
                app.submitted_at
                    .map(|t| t.to_rfc3339())
                    .unwrap_or_else(|| "-".to_string())
            );
            if let Some(form) = &app.form_data {
                println!(
                    "\n  Form Data:\n{}",
                    serde_json::to_string_pretty(form).unwrap_or_else(|_| form.to_string())
                );
            }
        }
        ApplyAction::Approve { id, faux } => {
            let full_id = resolve_application_id(&db, &id).await?;
            let (pipeline, _) = runtime::build_pipeline(config, &db, faux, None).await?;
            let msg = pipeline
                .approve_application(&full_id, "cli:operator", "cli")
                .await?;
            println!("{}", msg);
        }
        ApplyAction::Prepare { id, faux } => {
            let full_id = resolve_application_id(&db, &id).await?;
            let (pipeline, _) = runtime::build_pipeline(config, &db, faux, None).await?;
            println!(
                "{}",
                serde_json::to_string_pretty(&pipeline.prepare_application(&full_id).await?)?
            );
        }
        ApplyAction::Skip { id } => {
            let full_id = resolve_application_id(&db, &id).await?;
            let (pipeline, _) = runtime::build_pipeline(config, &db, false, None).await?;
            pipeline.skip_application(&full_id).await?;
            println!("Skipped application {}", full_id);
        }
        ApplyAction::Complete { id, receipt } => {
            anyhow::ensure!(
                !receipt.trim().is_empty(),
                "A receipt or operator confirmation note is required"
            );
            let full_id = resolve_application_id(&db, &id).await?;
            let (pipeline, _) = runtime::build_pipeline(config, &db, false, None).await?;
            pipeline.mark_application_completed(&full_id).await?;
            AuditRepo::log(
                db.pool(),
                "manual_application_receipt",
                Some(&full_id),
                Some(&serde_json::json!({"receipt":receipt,"verification":"operator_reported"})),
            )
            .await?;
            println!("Marked application {} as manually submitted", full_id);
        }
    }

    db.close().await;
    Ok(())
}

async fn resolve_application_id(db: &Database, id_or_prefix: &str) -> Result<String> {
    let recent = ApplicationRepo::recent(db.pool(), 500).await?;
    let matches: Vec<String> = recent
        .into_iter()
        .map(|r| r.id)
        .filter(|id| id == id_or_prefix || id.starts_with(id_or_prefix))
        .collect();
    match matches.len() {
        0 => anyhow::bail!("No application matching '{}'", id_or_prefix),
        1 => Ok(matches.into_iter().next().unwrap()),
        _ => anyhow::bail!(
            "Ambiguous application prefix '{}'; provide more characters",
            id_or_prefix
        ),
    }
}

/// Answer Bank commands for saving and testing reusable application question responses.
async fn cmd_answers(action: AnswersAction, config: &AppConfig) -> Result<()> {
    let db = Database::new(&config.database_path).await?;

    match action {
        AnswersAction::List => {
            let rows = AnswerBankRepo::all(db.pool()).await?;
            if rows.is_empty() {
                println!("Answer bank is empty. Add entries with `get-hired answers add <pattern> <answer>`.");
            } else {
                println!("\nAnswer Bank ({} entries):\n", rows.len());
                for row in rows {
                    let badge = if row.is_sensitive {
                        "SENSITIVE"
                    } else {
                        "standard "
                    };
                    println!(
                        "  {} | [{}] pattern: {:?} => {:?}",
                        &row.id[..10.min(row.id.len())],
                        badge,
                        row.question_pattern,
                        row.answer
                    );
                }
            }
        }
        AnswersAction::Add {
            pattern,
            answer,
            sensitive,
        } => {
            let id = format!("ans-{}", uuid::Uuid::new_v4().simple());
            AnswerBankRepo::upsert(db.pool(), &id, &pattern, &answer, sensitive).await?;
            println!(
                "Saved answer bank entry {} (sensitive={}): {:?} => {:?}",
                id, sensitive, pattern, answer
            );
        }
        AnswersAction::Match { question } => {
            let matches = AnswerBankRepo::find_matching(db.pool(), &question).await?;
            if matches.is_empty() {
                println!("No saved answer bank entries match {:?}", question);
            } else {
                println!("\nMatching Answer Bank Entries ({}):", matches.len());
                for m in matches {
                    println!(
                        "  * [{}] pattern={:?} => {:?}",
                        if m.is_sensitive {
                            "sensitive"
                        } else {
                            "standard"
                        },
                        m.question_pattern,
                        m.answer
                    );
                }
            }
        }
    }

    db.close().await;
    Ok(())
}

/// Gmail OAuth2 setup, loopback auth, and verification commands.
async fn cmd_gmail(
    action: GmailAction,
    cli_cfg: Option<&str>,
    config: &mut AppConfig,
) -> Result<()> {
    match action {
        GmailAction::Setup {
            client_id,
            client_secret,
            sender_email,
        } => {
            config.gmail.client_id = Some(client_id);
            config.gmail.client_secret = Some(client_secret);
            config.gmail.sender_email = Some(sender_email.clone());
            config.gmail.enabled = true;
            if config.gmail.redirect_port == 0 {
                config.gmail.redirect_port = 8765;
            }
            let saved = config.save(cli_cfg)?;
            println!(
                "Saved Gmail OAuth2 client settings for {} in {}",
                sender_email,
                saved.display()
            );
            println!("Next step: run `get-hired gmail auth` to authorize via browser.");
            Ok(())
        }
        GmailAction::Auth => {
            let client = GmailClient::new(config.gmail.clone())?;
            let refresh_token = client.run_local_oauth_flow().await?;
            config.gmail.refresh_token = Some(refresh_token);
            config.gmail.enabled = true;
            let saved = config.save(cli_cfg)?;
            println!("Saved Gmail OAuth2 refresh_token to {}", saved.display());
            println!("Verify with: get-hired gmail test");
            Ok(())
        }
        GmailAction::Test => {
            let client = GmailClient::new(config.gmail.clone())?;
            let email = client.verify_profile().await?;
            println!("Gmail OAuth2 connected successfully as {}", email);
            Ok(())
        }
        GmailAction::Show => {
            println!("\nGmail OAuth2 Configuration:\n");
            println!("  Enabled:       {}", config.gmail.enabled);
            println!(
                "  Sender email:  {}",
                config.gmail.sender_email.as_deref().unwrap_or("(not set)")
            );
            println!(
                "  Client ID:     {}",
                mask_secret(config.gmail.client_id.as_deref())
            );
            println!(
                "  Client Secret: {}",
                mask_secret(config.gmail.client_secret.as_deref())
            );
            println!(
                "  Refresh Token: {}",
                mask_secret(config.gmail.refresh_token.as_deref())
            );
            println!("  Redirect Port: {}", config.gmail.redirect_port);
            Ok(())
        }
    }
}

/// Show current status.
async fn cmd_status(config: &AppConfig) -> Result<()> {
    let db = Database::new(&config.database_path).await?;
    let recent = OpportunityRepo::recent(db.pool(), 5).await?;
    let stage_counts = OpportunityRepo::count_by_stage(db.pool()).await?;
    let audit = AuditRepo::recent(db.pool(), 5).await?;
    let evidence_count = EvidenceRepo::all(db.pool()).await?.len();
    let profile = ProfileRepo::load(db.pool()).await?;
    let pending_drafts = DraftRepo::by_status(db.pool(), DraftStatus::PendingApproval, 100)
        .await?
        .len();
    let sent_count = SentMessageRepo::recent(db.pool(), 100).await?.len();
    let reply_count = SentMessageRepo::count_replies(db.pool()).await?;
    let scheduled_fu = FollowupRepo::recent(db.pool(), 100)
        .await?
        .into_iter()
        .filter(|f| f.status == "scheduled")
        .count();
    let recent_apps = ApplicationRepo::recent(db.pool(), 500).await?;
    let pending_apps = recent_apps
        .iter()
        .filter(|a| a.status == "pending_approval")
        .count();
    let paused_apps = recent_apps.iter().filter(|a| a.status == "filling").count();
    let submitted_apps = recent_apps
        .iter()
        .filter(|a| a.status == "submitted")
        .count();
    let answer_bank_count = AnswerBankRepo::all(db.pool()).await?.len();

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
    println!(
        "   Gmail OAuth2:  {}",
        if config.gmail.enabled && config.gmail.refresh_token.is_some() {
            "configured"
        } else {
            "unconfigured (dry-run ready)"
        }
    );
    println!(
        "   Outreach:      pending_drafts={} | sent={} | replies={} | followups_queued={}",
        pending_drafts, sent_count, reply_count, scheduled_fu
    );
    println!(
        "   Applications:  total={} | pending={} | paused_or_filling={} | submitted={} | answer_bank={}",
        recent_apps.len(),
        pending_apps,
        paused_apps,
        submitted_apps,
        answer_bank_count
    );
    println!(
        "   Apply Driver:  enabled={} | headless={} | script={}",
        config.apply.enabled, config.apply.headless, config.apply.sidecar_script
    );
    println!(
        "   Plugin API:    v{} (protocol={}) | MCP enabled={} servers={}",
        PLUGIN_API_VERSION,
        PLUGIN_PROTOCOL_VERSION,
        config.mcp.enabled,
        config.mcp.servers.len()
    );
    println!(
        "   Sources:       yc={} hn={} gh={} lever={} ashby={} workable={} rss={}",
        config.sources.yc_enabled,
        config.sources.hn_enabled,
        config.sources.greenhouse_boards.len(),
        config.sources.lever_companies.len(),
        config.sources.ashby_boards.len(),
        config.sources.workable_accounts.len(),
        config.sources.rss_feeds.len()
    );

    if !stage_counts.is_empty() {
        let summary: Vec<String> = stage_counts
            .into_iter()
            .map(|(s, c)| format!("{}={}", s, c))
            .collect();
        println!("   Pipeline:      {}", summary.join(" | "));
    }

    if recent.is_empty() {
        println!("\n   No opportunities discovered yet.");
    } else {
        println!("\n   Recent opportunities:");
        for opp in &recent {
            let score = opp
                .score
                .map(|s| format!(" ({:.0}%)", s * 100.0))
                .unwrap_or_default();
            println!(
                "     * [{}]{} {} at {} ({})",
                opp.stage, score, opp.title, opp.company, opp.source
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
async fn cmd_tui(faux: bool, config: &AppConfig) -> Result<()> {
    if !std::io::stdout().is_terminal() {
        anyhow::bail!("`get-hired tui` requires an interactive terminal (TTY).");
    }
    let db = Database::new(&config.database_path).await?;
    let result = tui::run_tui(config, &db, faux).await;
    db.close().await;
    result
}

/// LLM management commands.
async fn cmd_llm(action: LlmAction, cli_cfg: Option<&str>, config: &mut AppConfig) -> Result<()> {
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
                        Ok(()) => {
                            println!("  [OK] {} ({} / {})", label, cfg.provider, cfg.model)
                        }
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
                println!(
                    "   Tip: message /start to your bot, then save your chat ID with --chat-id <ID>"
                );
            }
            println!("   Test with: get-hired telegram test");
            Ok(())
        }
        TelegramAction::Test { send_sample } => {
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
                    resp.description
                        .unwrap_or_else(|| "unknown error".to_string())
                );
            }

            if send_sample {
                let tg = TelegramChannel::new(token, config.telegram.chat_id);
                tg.send(Outbound {
                    kind: OutboundKind::StatusUpdate,
                    text: "<b>get-hired</b> Telegram connection verified!".to_string(),
                    buttons: vec![],
                    metadata: None,
                })
                .await?;
                println!(
                    "Sent verification message to chat_id {:?}",
                    config.telegram.chat_id
                );
            }
            Ok(())
        }
        TelegramAction::Digest { preview, limit } => {
            let db = Database::new(&config.database_path).await?;
            let (pipeline, tg_opt) = runtime::build_pipeline(config, &db, preview, None).await?;
            let profile = ProfileRepo::load(db.pool()).await?;
            let min_score = profile
                .as_ref()
                .map(|p| p.safety_limits.min_score_threshold)
                .unwrap_or(0.7);
            let items = pipeline
                .build_digest_items(min_score, limit as i64, &HashMap::new())
                .await?;
            let messages = format_digest_messages(&items, config.dry_run);

            if preview {
                println!("\n--- Telegram Digest Preview ({} items) ---", items.len());
                for msg in &messages {
                    println!("{}\n", msg.text);
                }
            } else {
                let tg = tg_opt.ok_or_else(|| {
                    anyhow::anyhow!(
                        "Telegram is not configured. Run `get-hired telegram setup <TOKEN> --chat-id <ID>` or pass --preview"
                    )
                })?;
                for msg in messages {
                    tg.send(msg).await?;
                }
                println!("Sent Telegram digest ({} items).", items.len());
            }

            db.close().await;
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

/// Model Context Protocol (MCP) client configuration and stdio server commands.
async fn cmd_mcp(action: McpAction, cli_cfg: Option<&str>, config: &mut AppConfig) -> Result<()> {
    match action {
        McpAction::List => {
            println!("\nMCP Integrations (enabled={}):\n", config.mcp.enabled);
            if config.mcp.servers.is_empty() {
                println!(
                    "  No external MCP servers configured.\n  Add one with: get-hired mcp add fetch npx --arg -y --arg @modelcontextprotocol/server-fetch"
                );
            } else {
                for s in &config.mcp.servers {
                    let tier = if s.read_only { "read-only" } else { "gated" };
                    println!(
                        "  * {} [enabled={}, {}] => {} {}",
                        s.name,
                        s.enabled,
                        tier,
                        s.command,
                        s.args.join(" ")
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
            config.mcp.servers.retain(|s| s.name != name);
            config.mcp.servers.push(McpServerSpec {
                name: name.clone(),
                command: command.clone(),
                args: args.clone(),
                read_only: !gated,
                enabled: true,
                ..Default::default()
            });
            config.mcp.enabled = true;
            let saved = config.save(cli_cfg)?;
            println!(
                "Saved MCP server '{}' (read_only={}) to {}",
                name,
                !gated,
                saved.display()
            );
            Ok(())
        }
        McpAction::Remove { name } => {
            let before = config.mcp.servers.len();
            config.mcp.servers.retain(|s| s.name != name);
            if config.mcp.servers.len() == before {
                anyhow::bail!("No MCP server named '{}'", name);
            }
            let saved = config.save(cli_cfg)?;
            println!("Removed MCP server '{}' from {}", name, saved.display());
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
                println!(
                    "Connecting MCP server '{}' ({} {})...",
                    spec.name,
                    spec.command,
                    spec.args.join(" ")
                );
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

/// Show frozen Plugin API contract version and active/configured plugin manifests.
fn cmd_plugins(config: &AppConfig) -> Result<()> {
    let sources = runtime::build_sources(config, false)?;
    let reg = runtime::list_plugin_manifests(config, &sources);
    let stats = reg.stats();

    println!("\nget-hired Plugin API\n");
    println!("  API Version:      {}", PLUGIN_API_VERSION);
    println!("  Protocol Version: {}", PLUGIN_PROTOCOL_VERSION);
    println!(
        "  Totals:           {} sources | {} tools ({} read-only) | {} hooks | {} manifests\n",
        stats.sources, stats.tools_total, stats.tools_read_only, stats.hooks, stats.manifests
    );

    println!("  Extension Traits (frozen in get-hired-plugin-api):");
    println!("    - Source  (async discover -> Vec<Opportunity>)");
    println!("    - Tool    (JSON Schema + async call -> Value; MCP-compatible)");
    println!("    - Hook    (PipelineEvent -> Continue | Annotate | Modify | Veto)");
    println!("    - Channel (async outbound send + Inbound event stream)");
    println!();

    for m in reg.manifests() {
        let tier = if m.read_only { "read-only" } else { "gated" };
        println!(
            "  * [{:?}] {} ({}, {}) — {}",
            m.kind, m.name, m.transport, tier, m.description
        );
    }
    Ok(())
}

/// Config management commands.
fn cmd_config(action: ConfigAction, cli_cfg: Option<&str>, config: &mut AppConfig) -> Result<()> {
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
                sanitized.scoring_llm.api_key =
                    Some(mask_secret(config.scoring_llm.api_key.as_deref()));
            }
            if sanitized.drafting_llm.api_key.is_some() {
                sanitized.drafting_llm.api_key =
                    Some(mask_secret(config.drafting_llm.api_key.as_deref()));
            }
            if sanitized.embedding_llm.api_key.is_some() {
                sanitized.embedding_llm.api_key =
                    Some(mask_secret(config.embedding_llm.api_key.as_deref()));
            }
            if sanitized.telegram.bot_token.is_some() {
                sanitized.telegram.bot_token =
                    Some(mask_secret(config.telegram.bot_token.as_deref()));
            }
            if sanitized.gmail.client_secret.is_some() {
                sanitized.gmail.client_secret =
                    Some(mask_secret(config.gmail.client_secret.as_deref()));
            }
            if sanitized.gmail.refresh_token.is_some() {
                sanitized.gmail.refresh_token =
                    Some(mask_secret(config.gmail.refresh_token.as_deref()));
            }
            let resolved = toml::to_string_pretty(&sanitized)?;
            println!("{}", resolved);
            Ok(())
        }
        ConfigAction::Path => {
            println!("{}", AppConfig::resolve_config_path(cli_cfg).display());
            Ok(())
        }
        ConfigAction::SetDryRun { enabled } => {
            config.dry_run = enabled;
            config.safety.dry_run = enabled;
            let saved = config.save(cli_cfg)?;
            println!(
                "Set dry_run={} in {} ({})",
                enabled,
                saved.display(),
                if enabled {
                    "safe simulated sends"
                } else {
                    "LIVE outreach sending enabled"
                }
            );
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
        ("applications", "csv") => {
            let rows = ApplicationRepo::recent(db.pool(), 1000).await?;
            let mut out = String::from(
                "id,opportunity_id,platform,status,screenshot_path,submitted_at,created_at\n",
            );
            for r in rows {
                out.push_str(&format!(
                    "{},{},{},{},{},{},{}\n",
                    csv_escape(&r.id),
                    csv_escape(&r.opportunity_id),
                    csv_escape(&r.platform),
                    csv_escape(&r.status),
                    csv_escape(r.screenshot_path.as_deref().unwrap_or("")),
                    csv_escape(r.submitted_at.as_deref().unwrap_or("")),
                    csv_escape(&r.created_at),
                ));
            }
            out
        }
        ("answers", "csv") => {
            let rows = AnswerBankRepo::all(db.pool()).await?;
            let mut out = String::from("id,question_pattern,answer,is_sensitive,created_at\n");
            for r in rows {
                out.push_str(&format!(
                    "{},{},{},{},{}\n",
                    csv_escape(&r.id),
                    csv_escape(&r.question_pattern),
                    csv_escape(&r.answer),
                    r.is_sensitive,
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
                "drafts" => serde_json::to_value(DraftRepo::recent(db.pool(), 1000).await?)?,
                "applications" => {
                    serde_json::to_value(ApplicationRepo::recent(db.pool(), 1000).await?)?
                }
                "answers" => serde_json::to_value(AnswerBankRepo::all(db.pool()).await?)?,
                "audit" => serde_json::to_value(AuditRepo::recent(db.pool(), 1000).await?)?,
                "profile" => serde_json::to_value(ProfileRepo::load(db.pool()).await?)?,
                "all" => serde_json::json!({
                    "profile": ProfileRepo::load(db.pool()).await?,
                    "evidence": EvidenceRepo::all(db.pool()).await?,
                    "opportunities": OpportunityRepo::recent(db.pool(), 1000).await?,
                    "drafts": DraftRepo::recent(db.pool(), 1000).await?,
                    "applications": ApplicationRepo::recent(db.pool(), 1000).await?,
                    "answer_bank": AnswerBankRepo::all(db.pool()).await?,
                    "sent_messages": SentMessageRepo::recent(db.pool(), 1000).await?,
                    "followups": FollowupRepo::recent(db.pool(), 1000).await?,
                    "audit_log": AuditRepo::recent(db.pool(), 1000).await?,
                }),
                other => anyhow::bail!(
                    "Unknown export target '{}'. Expected: opportunities, drafts, applications, answers, evidence, audit, profile, all",
                    other
                ),
            };
            serde_json::to_string_pretty(&val)?
        }
        (other, fmt_name) => {
            anyhow::bail!(
                "Unsupported export combination target='{}', format='{}'. Use json or csv (for evidence/opportunities/applications/answers/audit).",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_draft_status() {
        assert_eq!(
            parse_draft_status("pending"),
            Some(DraftStatus::PendingApproval)
        );
        assert_eq!(
            parse_draft_status("pending_approval"),
            Some(DraftStatus::PendingApproval)
        );
        assert_eq!(
            parse_draft_status("PENDING"),
            Some(DraftStatus::PendingApproval)
        );
        assert_eq!(parse_draft_status("sent"), Some(DraftStatus::Sent));
        assert_eq!(parse_draft_status("approved"), Some(DraftStatus::Approved));
        assert_eq!(parse_draft_status("skipped"), Some(DraftStatus::Skipped));
        assert_eq!(parse_draft_status("edited"), Some(DraftStatus::Edited));
        assert_eq!(
            parse_draft_status("generated"),
            Some(DraftStatus::Generated)
        );
        assert_eq!(parse_draft_status("unknown"), None);
    }
}
